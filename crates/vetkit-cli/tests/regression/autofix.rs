use std::fs;

use serde_json::Value;

use super::{project, rule, run};

#[test]
fn diff_previews_only_the_final_validated_bytes() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let first = rule("a", "report($A)", "other($A)");
    let competing = rule("b", "report($A)", "unused($A)");
    let last = rule("c", "other($A)", "done($A)");
    fs::write(
        root.join("rules/test.yaml"),
        format!("{first}---\n{competing}---\n{last}"),
    )
    .unwrap();
    let path = root.join("main.py");
    let original = "report(1)";
    fs::write(&path, original).unwrap();
    let diff = run(root, &["fix", "--diff", "main.py"], 0);
    assert_eq!(diff,"--- a/main.py\n+++ b/main.py\n@@ -1 +1 @@\n-report(1)\n\\ No newline at end of file\n+done(1)\n");
    assert_eq!(
        diff,
        run(root, &["fix", "--dry-run", "--diff", "main.py"], 0)
    );
    let report: Value = serde_json::from_str(&run(
        root,
        &["fix", "--dry-run", "--format", "agent", "main.py"],
        0,
    ))
    .unwrap();
    assert_eq!(report["schema_version"], "vetkit.fix.v1");
    assert_eq!(report["dry_run"], true);
    assert_eq!(report["files"][0]["diff"], diff);
    assert_eq!(report["files"][0]["passes"], 2);
    assert_eq!(report["notices"][0]["action"], "deferred");
    assert_eq!(report["notices"][0]["reason"], "overlapping_edits");
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let applied: Value =
        serde_json::from_str(&run(root, &["fix", "--format", "agent", "main.py"], 0)).unwrap();
    assert_eq!(applied["summary"], report["summary"]);
    assert_eq!(applied["dry_run"], false);
    assert_eq!(fs::read_to_string(&path).unwrap(), "done(1)\n");
    assert_eq!(run(root, &["fix", "--diff", "main.py"], 0), "");
}

#[test]
fn unsafe_preview_needs_explicit_opt_in() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(
        root.join("rules/test.yaml"),
        rule("risky", "report($A)", "other($A)").replace("safety: safe", "safety: unsafe"),
    )
    .unwrap();
    let path = root.join("main.py");
    fs::write(&path, "report(1)\n").unwrap();
    let report: Value = serde_json::from_str(&run(
        root,
        &["fix", "--format", "agent", "--diff", "main.py"],
        0,
    ))
    .unwrap();
    assert_eq!(report["notices"][0]["action"], "skipped");
    assert_eq!(report["notices"][0]["reason"], "unsafe_fix");
    assert_eq!(report["notices"][0]["rule_ids"][0], "test/risky");
    assert_eq!(report["summary"]["files"], 0);
    assert!(run(root, &["fix", "--diff", "--unsafe-fixes", "main.py"], 0).contains("+other(1)"));
    assert_eq!(fs::read_to_string(path).unwrap(), "report(1)\n");
}

#[test]
fn oscillation_and_syntax_errors_never_reach_disk() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let path = root.join("rules/test.yaml");
    let src = root.join("main.py");
    let original = "report(1)\n";
    fs::write(&src, original).unwrap();
    let first = rule("a", "report($A)", "other($A)");
    let second = rule("b", "other($A)", "report($A)");
    fs::write(root.join("other.py"), "x = 1").unwrap();
    for (yaml, reason) in [
        (format!("{first}---\n{second}"), "oscillation"),
        (rule("bad", "report($A)", "x = )"), "syntax_regression"),
        (
            rule("grow", "report($A)", "report(other($A))"),
            "pass_limit",
        ),
    ] {
        fs::write(&path, yaml).unwrap();
        let report: Value = serde_json::from_str(&run(
            root,
            &[
                "fix",
                "--dry-run",
                "--format",
                "agent",
                "main.py",
                "other.py",
            ],
            2,
        ))
        .unwrap();
        assert_eq!(report["notices"][0]["action"], "refused");
        assert_eq!(report["notices"][0]["reason"], reason);
        assert_eq!(report["notices"][0]["file"], "main.py");
        assert_eq!(report["summary"]["refused"], 1);
        assert_eq!(report["summary"]["files"], 1);
        assert_eq!(report["files"][0]["file"], "other.py");
        assert_eq!(fs::read_to_string(root.join("other.py")).unwrap(), "x = 1");
        assert_eq!(run(root, &["fix", "--diff", "main.py"], 2), "");
        run(root, &["fix", "main.py"], 2);
        assert_eq!(fs::read_to_string(&src).unwrap(), original);
    }
}

#[test]
fn dry_run_skips_telemetry_and_reports_staged_errors() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[telemetry]\nenabled = true\njsonl_path = 'metrics.jsonl'\n",
    )
    .unwrap();
    fs::write(root.join("sample.py"), "x = 1").unwrap();
    assert!(run(root, &["fix", "--diff", "sample.py"], 0).contains("+x = 1"));
    assert!(!root.join("metrics.jsonl").exists());
    let error: Value = serde_json::from_str(&run(
        root,
        &["fix", "--format", "agent", "--dry-run", "--staged"],
        2,
    ))
    .unwrap();
    assert!(error["error"]
        .as_str()
        .unwrap()
        .contains("staged files are read-only"));
    assert_eq!(fs::read_to_string(root.join("sample.py")).unwrap(), "x = 1");
}
