use ast_grep_language::{LanguageExt, SupportLang};

#[path = "../examples/write_guards.rs"]
mod policy;
use policy::Contract;

const STARTER: &str = "if target.exists() && !force { bail!(\"exists\"); }";
const BASELINE: &str = "let base = baseline::Snapshot::try_from(&result)?;";

fn check(contract: Contract, prefix: &str) -> Result<(), String> {
    let source = match contract {
        Contract::Starter => format!("fn cmd_init() {{ /* π */ {prefix} fs::write(&target, starter)?; }}"),
        Contract::Baseline => format!("fn run_check() {{ if let Some(write_path) = args.write_baseline {{ {prefix} base.save(&write_path)?; }} }}"),
    };
    let tree = SupportLang::Rust.ast_grep(&source);
    let result = contract.check(&tree.root(), "app.rs");
    if let Err(message) = &result
        && message.starts_with("unguarded")
    {
        let start = source
            .find(match contract {
                Contract::Starter => "fs::write",
                Contract::Baseline => "base.save",
            })
            .ok_or("fixture missing write")?;
        assert!(message.contains(&format!("bytes {start}..")), "{message}");
    }
    result
}

#[test]
fn all_arrivals_not_just_a_nearby_check() {
    check(Contract::Starter, STARTER).unwrap();
    check(
        Contract::Starter,
        &format!("if enabled {{ {STARTER} }} else {{ {STARTER} }}"),
    )
    .unwrap();
    for prefix in [
        String::new(),
        format!("if enabled {{ {STARTER} }}"),
        format!("if enabled {{}} else {{ {STARTER} }}"),
        format!("{} {{}}", STARTER.split_once('{').unwrap().0),
    ] {
        assert!(
            check(Contract::Starter, &prefix)
                .unwrap_err()
                .starts_with("unguarded"),
            "{prefix}"
        );
    }
}

#[test]
fn only_the_checked_binding_for_this_run_can_reach_the_write() {
    check(Contract::Baseline, BASELINE).unwrap();
    assert!(check(Contract::Baseline, "")
        .unwrap_err()
        .starts_with("unguarded"));
    for prefix in [
        BASELINE.replace("&result", "&other"),
        BASELINE.replace('?', ""),
        BASELINE.replace("let base", "let other"),
        format!("if enabled {{ {BASELINE} }} else {{ {BASELINE} }}"),
        format!("{BASELINE} let base = other;"),
        format!("{BASELINE} base.provenance = other.provenance.take();"),
        "let mut base = Baseline::from_diagnostics(&result.diagnostics);".into(),
    ] {
        assert!(
            check(Contract::Baseline, &prefix)
                .unwrap_err()
                .contains("unsupported"),
            "{prefix}"
        );
    }
}

#[test]
fn invalidation_and_unknown_effects_are_distinct() {
    let replaced = format!("{STARTER} let target = cwd.join(LintpileConfig::FILE_NAME);");
    assert!(check(Contract::Starter, &replaced)
        .unwrap_err()
        .starts_with("unguarded"));
    for prefix in [
        "change!();",
        "while ready { work(); }",
        "if enabled { reset(); }",
        "let target = ;",
    ] {
        let message = check(Contract::Starter, &format!("{STARTER} {prefix}")).unwrap_err();
        assert!(message.contains("unsupported"), "{message}");
    }
    assert!(check(Contract::Baseline, "bail!(\"always\");")
        .unwrap_err()
        .contains("no verified arrival"));
}

#[test]
fn a_later_refusal_does_not_guard_an_earlier_write() {
    let write = "base.save(&write_path)?;";
    for (body, expected) in [
        (format!("{write} {BASELINE}"), "unguarded"),
        (
            format!("{BASELINE} {write} {write}"),
            "changed write inventory",
        ),
        (
            format!("{BASELINE} other.save(&write_path)?;"),
            "changed write inventory",
        ),
        (
            format!("if !result.metrics.source_coverage.incomplete() {{ bail!(); }} {write}"),
            "unsupported",
        ),
    ] {
        let source = format!(
            "fn run_check() {{ if let Some(write_path) = args.write_baseline {{ {body} }} }}"
        );
        let tree = SupportLang::Rust.ast_grep(&source);
        let error = Contract::Baseline
            .check(&tree.root(), "app.rs")
            .unwrap_err();
        assert!(error.starts_with(expected), "{error}");
    }
}
