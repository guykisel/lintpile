#[path = "../examples/stdout_contracts.rs"]
mod policy;

use lintpile_core::{FileContext, Inventory, Severity, WorkspaceAnalysis};
use policy::{audit, Contract, Gap, Routing};
use std::collections::BTreeMap;

const REPORT: &str = "print(json.dumps(row))";
const LOG: &str = "print('loading π')";

fn source(body: &str) -> FileContext {
    let text = format!(
        "import json, sys\ndef emit(row, machine):\n    {}\n",
        body.replace('\n', "\n    ")
    );
    FileContext::from_bytes("export.py".into(), "export.py".into(), text.into_bytes())
}

fn checked(body: &str, contract: Contract, routing: Routing) -> WorkspaceAnalysis {
    let (result, stop) = audit(&source(body), "emit", &BTreeMap::new(), contract, routing);
    assert_eq!(stop.gap.and_then(Gap::site), None, "{body}");
    assert_eq!(result.inventory, Inventory::Complete, "{body}");
    result
}

#[test]
fn report_and_conflicting_writer_have_distinct_original_spans() {
    for body in [
        format!("{LOG}\n{REPORT}"),
        format!("{REPORT}\n{LOG}"),
        format!("{LOG}\nx = 1\n{REPORT}"),
    ] {
        let file = source(&body);
        let result = checked(&body, Contract::Json, Routing::Separate);
        assert_eq!(result.diagnostics.len(), 1);
        let hit = &result.diagnostics[0];
        assert_eq!(hit.rule_id, "io/single-json");
        assert_eq!(hit.severity, Severity::Warning);
        assert!(hit.fix.is_none());
        assert_eq!(file.snippet(hit.location.span.unwrap()), Some(LOG));
        assert_eq!(
            file.snippet(hit.related[0].location.span.unwrap()),
            Some(REPORT)
        );
    }
}

#[test]
fn same_writes_different_receiver_and_transport() {
    for (noise, json, mcp) in [
        ("print()", 0, 1),
        ("print('  ')", 0, 1),
        (LOG, 1, 1),
        (r#"print('{"debug":true}')"#, 1, 1),
        (r#"print('{"jsonrpc":"2.0","method":"ping"}')"#, 1, 0),
        (REPORT, 1, 0),
    ] {
        let body = format!("{REPORT}\n{noise}");
        for (contract, count) in [(Contract::Json, json), (Contract::McpStdio, mcp)] {
            let result = checked(&body, contract, Routing::Separate);
            assert_eq!(result.diagnostics.len(), count, "{noise}");
        }
    }
    let empty = format!("print(file=sys.stderr)\n{REPORT}");
    assert_eq!(
        checked(&empty, Contract::McpStdio, Routing::Separate)
            .diagnostics
            .len(),
        0
    );
    assert_eq!(
        checked(&empty, Contract::McpStdio, Routing::Merged)
            .diagnostics
            .len(),
        1
    );
    let stderr = format!("print('status', file=sys.stderr)\n{REPORT}");
    for contract in [Contract::Json, Contract::McpStdio] {
        assert_eq!(
            checked(&stderr, contract, Routing::Separate)
                .diagnostics
                .len(),
            0
        );
        assert_eq!(
            checked(&stderr, contract, Routing::Merged)
                .diagnostics
                .len(),
            1
        );
    }
    assert_eq!(
        checked("pass", Contract::Json, Routing::Separate)
            .diagnostics
            .len(),
        1
    );
    assert_eq!(
        checked("pass", Contract::McpStdio, Routing::Separate)
            .diagnostics
            .len(),
        0
    );
}

#[test]
fn only_the_selected_path_contributes_events() {
    let body =
        format!("if not machine:\n    {LOG}\nelse:\n    {REPORT}\nif machine:\n    return\n{LOG}");
    for (mode, count) in [(true, 0), (false, 1)] {
        let flags = BTreeMap::from([("machine".into(), mode)]);
        let (result, _) = audit(
            &source(&body),
            "emit",
            &flags,
            Contract::Json,
            Routing::Separate,
        );
        assert_eq!(result.inventory, Inventory::Complete);
        assert_eq!(result.diagnostics.len(), count);
    }
    let changed = source("machine = False\nif machine:\n    print('x')");
    let (partial, _) = audit(
        &changed,
        "emit",
        &BTreeMap::from([("machine".into(), true)]),
        Contract::Json,
        Routing::Separate,
    );
    assert_eq!(partial.inventory, Inventory::Partial);
    assert_eq!(partial.diagnostics.len(), 0);
    let result = checked(
        &format!("if False:\n    {LOG}\n{REPORT}\nreturn 0\n{LOG}"),
        Contract::Json,
        Routing::Separate,
    );
    assert_eq!(result.diagnostics.len(), 0);
}

#[test]
fn uncertain_writes_do_not_certify_a_clean_stream_or_a_missing_document() {
    for body in [
        "progress()",
        "print('[')\nprint(json.dumps(row))\nprint(']')",
        "if machine:\n    print('x')",
        "print('x', file=log)",
        "print(row)",
        "print('x', end='')",
        "print(json.dumps(row, cls=Custom))",
        "print(json.dumps(row, sort_keys=check()))",
        "print(json.dumps(row, sort_keys=True, default=helper))",
        "f'{helper()}'",
        "print(x for x in row)",
        "print(f'{row}')",
    ] {
        let file = source(&format!("{body}\n{LOG}"));
        let (result, stop) = audit(
            &file,
            "emit",
            &BTreeMap::new(),
            Contract::Json,
            Routing::Separate,
        );
        assert_eq!(result.inventory, Inventory::Partial, "{body}");
        assert!(result.diagnostics.is_empty(), "{body}");
        assert_eq!(
            stop.gap.and_then(Gap::site).unwrap().start,
            "import json, sys\ndef emit(row, machine):\n    ".len()
        );
    }
    let (prefix, _) = audit(
        &source("print('debug')\nhelper()"),
        "emit",
        &BTreeMap::new(),
        Contract::McpStdio,
        Routing::Separate,
    );
    assert_eq!(prefix.inventory, Inventory::Partial);
    assert_eq!(prefix.diagnostics[0].rule_id, "io/mcp-stdio");
}

#[test]
fn ambiguous_entries_shadowing_and_invalid_syntax_are_not_proof() {
    for text in [
        "def emit(print): print('x')",
        "def emit(json): print(json.dumps(row))",
        "def emit(sys): print('x', file=sys.stderr)",
        "def emit(): pass\ndef emit(): pass",
        "def emit(): pass\n@wrapper\ndef emit(): pass",
        "def other(): pass",
        "def emit(:",
    ] {
        let file =
            FileContext::from_bytes("tool.py".into(), "tool.py".into(), text.as_bytes().to_vec());
        let (result, _) = audit(
            &file,
            "emit",
            &BTreeMap::new(),
            Contract::Json,
            Routing::Separate,
        );
        assert_eq!(result.inventory, Inventory::Partial, "{text}");
        assert_eq!(result.diagnostics.len(), 0);
    }
}

fn rust(body: &str) -> FileContext {
    FileContext::from_bytes(
        "export.rs".into(),
        "export.rs".into(),
        format!("fn emit(machine: bool) {{ {body} }}").into_bytes(),
    )
}

fn rust_result(body: &str) -> FileContext {
    FileContext::from_bytes(
        "export.rs".into(),
        "export.rs".into(),
        format!("fn emit(row: u32) -> serde_json::Result<()> {{ {body} Ok(()) }}").into_bytes(),
    )
}

#[test]
fn selected_paths_keep_statement_order_and_do_not_join_after_return() {
    let python = source(
        r#""""Export assets"""
count=2
if machine:
    print('1')
    return
else:
    print('ready')
print('2')"#,
    );
    let equivalent = rust(
        r#"
        let count = 2;
        if machine { println!("1"); return; } else { println!("ready"); }
        println!("2");"#,
    );
    for file in [python, equivalent] {
        for machine in [true, false] {
            let (result, e) = audit(
                &file,
                "emit",
                &BTreeMap::from([("machine".into(), machine)]),
                Contract::Json,
                Routing::Separate,
            );
            assert_eq!(result.inventory, Inventory::Complete, "{e:?}");
            assert_eq!(e.sites.len(), 3);
            assert_eq!(e.reached.len(), if machine { 1 } else { 2 });
            assert_eq!(result.diagnostics.len(), usize::from(!machine));
            if !machine {
                let d = &result.diagnostics[0];
                assert_eq!(d.location.span, Some(e.reached[0]));
                assert_eq!(d.related[0].location.span, Some(e.reached[1]));
            }
        }
    }
}

#[test]
fn opaque_code_retains_prefix_but_not_later_sites() {
    for file in [
        source("print('noise')\nhelper()\nprint(json.dumps(row, sort_keys=True))"),
        rust(r#"println!("noise"); helper(); println!("{}", serde_json::to_string(&report)?);"#),
    ] {
        let (result, e) = audit(
            &file,
            "emit",
            &BTreeMap::new(),
            Contract::Json,
            Routing::Separate,
        );
        assert!(matches!(e.gap, Some(Gap::Statement(_))));
        assert_eq!(e.sites.len(), 2, "{e:?}");
        assert_eq!(e.reached, [e.sites[0].site]);
        assert_eq!(result.diagnostics.len(), 1);
        assert_eq!(result.diagnostics[0].related.len(), 0);
        assert_eq!(result.inventory, Inventory::Partial);
        let (_, missing) = audit(
            &file,
            "other",
            &BTreeMap::new(),
            Contract::Json,
            Routing::Separate,
        );
        assert_eq!(missing.gap, Some(Gap::EntryUnavailable));
    }
}

#[test]
fn one_document_does_not_imply_one_line() {
    for file in [
        source("print(json.dumps(row, indent=2))"),
        rust_result(r#"println!("{}", serde_json::to_string_pretty(&row)?);"#),
    ] {
        let (json, e) = audit(
            &file,
            "emit",
            &BTreeMap::new(),
            Contract::Json,
            Routing::Separate,
        );
        assert_eq!(json.inventory, Inventory::Complete, "{e:?}");
        assert_eq!(json.diagnostics.len(), 0);
        let (mcp, e) = audit(
            &file,
            "emit",
            &BTreeMap::new(),
            Contract::McpStdio,
            Routing::Separate,
        );
        assert_eq!(mcp.inventory, Inventory::Partial);
        assert!(matches!(e.gap, Some(Gap::Multiline(_))));
    }
}

#[test]
fn rust_does_not_guess_effects_or_flags() {
    for body in [
        "let machine = false;",
        "let x = helper();",
        "return log();",
        "Ok(log())",
        "let r#machine = false;",
        r#"custom::println!("1");"#,
        r#"println!("{row}");"#,
        r#"println!("{}", serde_json::to_string(&get())?);"#,
        r#"println!("{}", other::to_string(&row)?);"#,
    ] {
        let (result, e) = audit(
            &rust(body),
            "emit",
            &BTreeMap::from([("machine".into(), true)]),
            Contract::Json,
            Routing::Separate,
        );
        assert!(matches!(e.gap, Some(Gap::Statement(_))), "{body}");
        assert_eq!(result.diagnostics.len(), 0);
    }
}

#[test]
fn compact_writers_share_routing_and_location_evidence() {
    let python =
        source("'Export'\nprint('ready', file=sys.stderr)\nprint(json.dumps(row, sort_keys=True))");
    let rs = rust_result(r#"eprintln!("ready"); println!("{}", serde_json::to_string(&row)?);"#);
    for file in [python, rs] {
        for routing in [Routing::Separate, Routing::Merged] {
            let (result, e) = audit(&file, "emit", &BTreeMap::new(), Contract::Json, routing);
            assert_eq!(e.gap, None);
            assert_eq!(e.reached.len(), 2);
            assert_eq!(
                result.diagnostics.len(),
                usize::from(routing == Routing::Merged)
            );
            if let Some(hit) = result.diagnostics.first() {
                assert_eq!(hit.location.span, Some(e.reached[0]));
                assert_eq!(hit.related[0].location.span, Some(e.reached[1]));
            }
        }
    }
}

#[test]
fn rust_rejects_shadowed_macros_and_unstable_choices() {
    for text in [
        "macro_rules! println { () => {} } fn emit(machine: bool) { println!(); }",
        "fn emit(mut machine: bool) {}",
        "fn emit(machine: i32) {}",
    ] {
        let file =
            FileContext::from_bytes("tool.rs".into(), "tool.rs".into(), text.as_bytes().to_vec());
        let (result, e) = audit(
            &file,
            "emit",
            &BTreeMap::from([("machine".into(), true)]),
            Contract::Json,
            Routing::Separate,
        );
        assert_eq!(e.gap, Some(Gap::EntryUnavailable), "{text}");
        assert_eq!(result.diagnostics.len(), 0);
    }
}

fn module(path: &str, text: &str) -> FileContext {
    FileContext::from_bytes(path.into(), path.into(), text.as_bytes().to_vec())
}

fn setup_cases(py_body: &str, rs_body: &str) -> [FileContext; 2] {
    let py=format!("import json\ndef emit():\n    row = load()\n    print(json.dumps(row))\ndef load():\n    {}\n",py_body.replace('\n',"\n    "));
    let rs = format!(
        r#"fn emit() -> Result<(),u8> {{
        let row = self::load()?;
        println!("1");
        Ok(())
    }}
    fn load() -> Result<u32,u8> {{ {rs_body} }}"#
    );
    [module("export.py", &py), module("export.rs", &rs)]
}

fn check_setup(file: &FileContext) -> (WorkspaceAnalysis, policy::Evidence) {
    audit(
        file,
        "emit",
        &BTreeMap::new(),
        Contract::Json,
        Routing::Separate,
    )
}

#[test]
fn caller_resumes_after_return_but_not_after_an_unknown_helper_effect() {
    for file in setup_cases(
        "return 1\nprint('dead')",
        r#"return Ok(1); println!("dead");"#,
    ) {
        let (result, e) = check_setup(&file);
        assert_eq!(e.gap, None, "{e:?}");
        assert!(e.setup.is_some());
        assert_eq!(e.reached.len(), 1);
        assert_eq!(result.diagnostics.len(), 0);
    }
    for file in setup_cases(
        "print('ready')\nunknown()\nreturn 1",
        r#"println!("ready"); unknown(); Ok(1)"#,
    ) {
        let (result, e) = check_setup(&file);
        assert!(matches!(e.gap, Some(Gap::Statement(_))), "{e:?}");
        assert_eq!(e.reached.len(), 1);
        assert_eq!(result.diagnostics.len(), 1);
        assert_eq!(result.diagnostics[0].related.len(), 0);
        assert!(file
            .snippet(e.gap.unwrap().site().unwrap())
            .unwrap()
            .starts_with("unknown()"));
    }
}

#[test]
fn competing_helper_output_precedes_the_writer_even_when_declared_later() {
    for file in setup_cases("print('ready')\nreturn 1", r#"println!("ready"); Ok(1)"#) {
        let (result, e) = check_setup(&file);
        assert_eq!(e.gap, None, "{e:?}");
        assert_eq!(e.reached.len(), 2);
        assert!(e.reached[0].start > e.reached[1].start);
        assert!(file.snippet(e.reached[0]).unwrap().contains("ready"));
        assert_eq!(result.diagnostics.len(), 1);
        assert_eq!(result.diagnostics[0].location.span, Some(e.reached[0]));
        assert_eq!(
            result.diagnostics[0].related[0].location.span,
            Some(e.reached[1])
        );
    }
}

#[test]
fn propagated_failure_is_not_success_without_a_document() {
    let [_, file] = setup_cases("pass", "Err(2)");
    let (result, e) = check_setup(&file);
    assert!(matches!(e.gap, Some(Gap::FailedSetup(_))), "{e:?}");
    assert_eq!(result.inventory, Inventory::Partial);
    assert_eq!(e.reached.len(), 0);
    assert_eq!(result.diagnostics.len(), 0);
    for body in [
        "other()",
        "Ok(compute())",
        "Err(compute())",
        "if true { Ok(1) } else { Err(2) }",
    ] {
        let [_, file] = setup_cases("pass", body);
        let (_, e) = check_setup(&file);
        assert!(matches!(e.gap, Some(Gap::Statement(_))), "{body} {e:?}");
        assert_eq!(e.reached.len(), 0);
    }
}

#[test]
fn do_not_cross_ambiguous_lazy_or_recursive_setup() {
    for text in [
        "def load(): return 1\ndef emit(load): load()",
        "def load(): return 1\nload = other\ndef emit(): load()",
        "def load(): return 1\ndef load(): return 2\ndef emit(): load()",
        "@wrap\ndef load(): return 1\ndef emit(): load()",
        "async def load(): print('no')\ndef emit(): load()",
        "def load():\n    print('no')\n    yield 1\ndef emit(): load()",
        "def emit(): emit()",
        "def load(): return 1\ndef emit(): load(arg())",
    ] {
        let (result, e) = check_setup(&module("test.py", text));
        assert_eq!(e.setup, None, "{text}");
        assert_eq!(result.inventory, Inventory::Partial);
        assert_eq!(result.diagnostics.len(), 0);
    }
    for text in [
        "fn load(){} fn emit(load: fn()){load();}",
        "async fn load(){} fn emit(){self::load();}",
        "fn load(){} fn load(){} fn emit(){self::load();}",
        "fn emit(){self::emit();}",
    ] {
        let (_, e) = check_setup(&module("test.rs", text));
        assert_eq!(e.setup, None, "{text}");
        assert!(e.gap.is_some());
    }
}

#[test]
fn framing_gaps_truncate_in_execution_order_not_source_order() {
    for file in [
        module(
            "test.py",
            "def emit():\n    load()\n    print('noise')\ndef load(): print('[')",
        ),
        module(
            "test.rs",
            r#"fn emit(){ self::load(); println!("noise"); } fn load(){println!("[");}"#,
        ),
    ] {
        let (result, e) = check_setup(&file);
        assert!(matches!(e.gap, Some(Gap::Fragment(_))));
        assert_eq!(e.sites.len(), 2);
        assert_eq!(e.reached.len(), 2);
        assert_eq!(result.diagnostics.len(), 0);
    }
    let file = module(
        "test.py",
        "def load(): print('ready')\ndef emit():\n    print('[')\n    load()",
    );
    let (result, e) = check_setup(&file);
    assert_eq!(e.reached.len(), 2);
    assert_eq!(result.diagnostics.len(), 0);
}

#[test]
fn helper_does_not_inherit_flags_or_expand_a_second_call() {
    for file in [
        module(
            "test.py",
            "def load():\n    if machine: print('noise')\ndef emit(machine): load()",
        ),
        module(
            "test.rs",
            r#"fn load(){if machine {println!("noise");}} fn emit(machine:bool){self::load();}"#,
        ),
        module(
            "test.py",
            "def load(): pass\ndef emit(machine):\n    load()\n    load()\n    print('noise')",
        ),
        module(
            "test.rs",
            r#"fn load(){} fn emit(machine:bool){self::load();self::load();println!("noise");}"#,
        ),
    ] {
        let (result, e) = audit(
            &file,
            "emit",
            &BTreeMap::from([("machine".into(), true)]),
            Contract::Json,
            Routing::Separate,
        );
        assert!(e.setup.is_some());
        assert!(e.gap.is_some());
        assert_eq!(e.reached.len(), 0);
        assert_eq!(result.diagnostics.len(), 0);
    }
}
