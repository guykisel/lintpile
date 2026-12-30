#[path = "../examples/stdout_contracts.rs"]
mod policy;

use lintpile_core::{FileContext, Inventory, Severity, WorkspaceAnalysis};
use policy::{audit, Contract, Routing};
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
    assert_eq!(stop, None, "{body}");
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
        "print(json.dumps(row, indent=2))",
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
            stop.unwrap().start,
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
