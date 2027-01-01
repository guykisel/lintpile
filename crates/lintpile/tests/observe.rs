#![cfg(feature = "yaml")]
use camino::Utf8Path;
use lintpile::{
    Check, Error,
    Observation::{self, *},
    Skip,
};
use std::fs;

const DBG: &str = "smells/rust-dbg-macro";

fn inspect(root: &Utf8Path, file: &str, rule: &str) -> Result<Observation, Error> {
    let expected = Check::new(root).run()?;
    let (report, observed) = Check::new(root).observe(file, rule)?;
    assert_eq!(report.diagnostics, expected.diagnostics);
    assert_eq!(report.metrics.enforcement, expected.metrics.enforcement);
    assert_eq!(report.metrics.files_scanned, expected.metrics.files_scanned);
    assert_eq!(
        format!("{:?}", report.metrics.source_coverage),
        format!("{:?}", expected.metrics.source_coverage)
    );
    Ok(observed)
}

#[test]
fn watch_one_file_without_changing_scope() -> Result<(), Error> {
    let dir = tempfile::tempdir()?;
    let root = Utf8Path::from_path(dir.path()).unwrap();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nexclude=['hidden.rs']\n",
    )?;
    // Keep the indexed walk active even if unrelated built-in triggers change.
    fs::create_dir(root.join("rules"))?;
    fs::write(root.join("rules/root.yaml"),"id: test/root\nlanguage: Rust\nseverity: warning\nmessage: root\nrule: {kind: source_file}\n")?;
    let hit = "fn main() { dbg!(2); }\n";
    for path in ["hidden.rs", "other.rs"] {
        fs::write(root.join(path), hit)?;
    }
    let evaluated = |calls, matches, suppressed| Evaluated {
        matcher_calls: Some(calls),
        matches,
        proposed: matches,
        suppressed,
        kept: matches - suppressed,
    };
    for (line, expected) in [
        ("drop(1);", Skipped(Skip::Prefilter)),
        ("let dbg = 1;", evaluated(0, 0, 0)),
        ("other!(dbg);", evaluated(1, 0, 0)),
        ("dbg!(1);", evaluated(1, 1, 0)),
        (
            "dbg!(1); // lintpile-ignore[smells/rust-dbg-macro]",
            evaluated(1, 1, 1),
        ),
    ] {
        fs::write(root.join("a.rs"), format!("fn main() {{\n{line}\n}}\n"))?;
        assert_eq!(inspect(root, "a.rs", DBG)?, expected, "{line}");
    }
    assert_eq!(inspect(root, "hidden.rs", DBG)?, NotScanned);
    let (selected, absent) = Check::new(root).paths(["other.rs"])?.observe("a.rs", DBG)?;
    assert_eq!(absent, NotScanned);
    assert_eq!(selected.metrics.files_scanned, 1);
    fs::write(root.join("a.rs"), [0xff])?;
    assert_eq!(inspect(root, "a.rs", DBG)?, Unavailable);
    assert_eq!(inspect(root, "other.rs", "unknown/id")?, Unavailable);
    assert!(Check::new(root).allow_cache().observe("a.rs", DBG).is_err());
    Ok(())
}

#[test]
fn target_and_binding_are_not_matcher_misses() -> Result<(), Error> {
    let dir = tempfile::tempdir()?;
    let root = Utf8Path::from_path(dir.path()).unwrap();
    fs::create_dir(root.join("rules"))?;
    fs::write(root.join("rules/probe.yaml"),"id: test/sleep\nlanguage: Python\nseverity: warning\nmessage: wait\nrule: {pattern: 'sleep($TIME)'}\nlintpile: {python_callee_binding: import, requires: {unreal: '>=5.5'}}\n")?;
    fs::write(root.join("export.py"), "sleep(2)\n")?;
    let check = |version| {
        fs::write(
            root.join("lintpile.toml"),
            format!("[linters.yaml]\nuse_builtins=false\n[targets]\nunreal='{version}'\n"),
        )?;
        inspect(root, "export.py", "test/sleep")
    };
    assert_eq!(check("4.27")?, Skipped(Skip::Target));
    assert!(matches!(
        check("5.5")?,
        Evaluated {
            matcher_calls: None,
            matches: 1,
            proposed: 0,
            ..
        }
    ));
    fs::write(root.join("export.py"), "from time import sleep\nsleep(2)\n")?;
    assert!(matches!(
        check("5.5")?,
        Evaluated {
            matcher_calls: None,
            matches: 1,
            proposed: 1,
            kept: 1,
            ..
        }
    ));
    Ok(())
}
