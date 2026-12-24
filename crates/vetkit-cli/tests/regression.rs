//! End-to-end contracts for the default umbrella binary.
#![cfg(all(feature = "files", feature = "yaml"))]

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::{tempdir, TempDir};

fn project() -> TempDir {
    let dir = tempdir().expect("temporary project");
    fs::write(
        dir.path().join("vetkit.toml"),
        "[workspace]\ncache_dir = '.cache'\n[policy]\nfail_on_categories = []\n",
    )
    .expect("write project configuration");
    dir
}

// Git hooks export repository paths that take precedence over current_dir.
// Isolate both setup and the CLI's own Git subprocesses from the caller.
fn project_command(program: &str) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(name);
        }
    }
    command
}

fn run(root: &Path, args: &[&str], code: i32) -> String {
    let output = project_command(env!("CARGO_BIN_EXE_vetkit"))
        .current_dir(root)
        .args(args)
        .output()
        .expect("run vetkit");
    assert_eq!(output.status.code(), Some(code), "{args:?} {output:?}");
    String::from_utf8(output.stdout).expect("UTF-8 report")
}

#[test]
fn fixture_annotations_cannot_supply_a_missing_literal_trigger() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[linters.yaml]\nuse_builtins=false\nrule_dirs=['rules']\n",
    )
    .unwrap();
    fs::create_dir(root.join("rules")).unwrap();
    let path = root.join("rules/demo.yaml");
    let rule = "id: demo/debug\nlanguage: Python\nseverity: warning\nmessage: Check this call\nrule:\n  pattern: trace()\nvetkit:\n  triggers: [debug]\n";
    fs::write(&path, rule).unwrap();
    let fixture = "# ruleid: demo/debug\r\ntrace()\r\n# ok: demo/debug\r\nother()\r\n";
    fs::create_dir(root.join("tests")).unwrap();
    let source = root.join("tests/demo.py");
    fs::write(&source, fixture).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vetkit"))
        .current_dir(root)
        .args(["test-rules", "tests"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("demo.py:2: prefilter changed diagnostics for demo/debug"),
        "{error}"
    );
    fs::write(path, rule.replace("[debug]", "[trace]")).unwrap();
    run(root, &["test-rules", "tests"], 0);
    assert_eq!(fs::read_to_string(source).unwrap(), fixture);
}

#[test]
fn privacy_pack_omits_source_even_for_a_second_finding_on_the_line() {
    let dir = project();
    let root = dir.path();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/telemetry-privacy");
    for subdir in ["privacy-rules", "tests"] {
        fs::create_dir(root.join(subdir)).unwrap();
    }
    for file in [
        "vetkit.toml",
        "privacy-rules/csharp.yaml",
        "privacy-rules/python.yaml",
        "tests/Telemetry.cs",
        "tests/telemetry.py",
    ] {
        fs::copy(example.join(file), root.join(file)).unwrap();
    }
    run(root, &["test-rules", "tests"], 0);
    let audit = run(root, &["lint-rules", "tests", "--format", "json"], 0);
    let report: Value = serde_json::from_str(&audit).unwrap();
    assert_eq!(report["findings"], serde_json::json!([]), "{audit}");
    fs::write(root.join("tests/telemetry.py"), "").unwrap();
    fs::write(
        root.join("privacy-rules/other.yaml"),
        "id: audit/tag\nlanguage: Python\nseverity: warning\nmessage: Review tag\nrule:\n  pattern: $S.set_attribute($K, $V)\n",
    )
    .unwrap();
    let source = "span.set_attribute(\"PRIVATE_SENTINEL\", player.email)\n";
    let path = root.join("game.py");
    fs::write(&path, source).unwrap();
    for format in ["human", "agent", "json", "sarif", "github"] {
        let report = run(root, &["check", "--format", format], 0);
        assert!(
            report.contains("privacy/python-contact-attribute"),
            "{format}"
        );
        assert!(report.contains("audit/tag"), "{format}");
        assert!(!report.contains("PRIVATE_SENTINEL"), "{format}");
    }
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
fn oversized_source_has_independent_coverage_findings_and_policy() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[workspace]\nvcs='none'\ncache_dir='.cache'\nmax_text_read_bytes=13\n[policy]\nfail_on_categories=[]\n",
    )
    .unwrap();
    fs::write(root.join("skip.py"), "#\nbreakpoint()\n").unwrap();
    fs::write(root.join("ok.png"), [0; 30]).unwrap();
    fs::write(root.join("exact.py"), "breakpoint()\n").unwrap();
    let agent = |args: &[&str], code| {
        let mut command = vec!["check", "--format", "agent"];
        command.extend_from_slice(args);
        serde_json::from_str::<Value>(&run(root, &command, code)).unwrap()
    };
    let report = agent(&["skip.py"], 0);
    assert_eq!(report["schema_version"], "vetkit.agent.v2");
    assert_eq!(report["summary"]["status"], "incomplete");
    assert_eq!(report["summary"]["enforcement"], "pass");
    assert_eq!(report["findings"], serde_json::json!([]));
    let strict = agent(&["skip.py", "--require-source"], 1);
    assert_eq!(strict["summary"]["enforcement"], "block");
    let shadow = agent(&["skip.py", "--require-source", "--shadow"], 0);
    assert_eq!(shadow["summary"]["enforcement"], "shadow");
    assert_eq!(shadow["summary"]["status"], "incomplete");
    let metadata = agent(&["ok.png", "--require-source"], 0);
    assert_eq!(metadata["summary"]["status"], "clean");
    let exact = agent(&["exact.py"], 1);
    assert_eq!(exact["summary"]["status"], "violations");
    let mixed = agent(&["skip.py", "exact.py", "--no-cache"], 1);
    assert_eq!(mixed["summary"]["status"], "incomplete");
    assert_eq!(mixed["findings"], exact["findings"]);
    let cached = agent(&["exact.py", "skip.py"], 1);
    assert_eq!(cached["findings"], mixed["findings"]);
    assert_eq!(
        cached["summary"]["source_coverage"],
        mixed["summary"]["source_coverage"]
    );
    let baseline = root.join("approved.json");
    fs::write(&baseline, "original").unwrap();
    run(
        root,
        &["check", "skip.py", "--write-baseline", "approved.json"],
        2,
    );
    assert_eq!(fs::read_to_string(baseline).unwrap(), "original");
}

#[test]
fn all_formats_report_source_gaps_on_warm_and_uncached_checks() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[workspace]\nvcs='none'\ncache_dir='.cache'\nmax_text_read_bytes=12\n",
    )
    .unwrap();
    fs::write(root.join("test.py"), "breakpoint()\n").unwrap();
    for format in ["human", "github", "json", "sarif", "agent"] {
        for cached in [false, true] {
            let mut args = vec!["check", "test.py", "--require-source", "--format", format];
            if !cached {
                args.push("--no-cache");
            }
            let report = run(root, &args, 1);
            if matches!(format, "human" | "github") {
                assert!(report.contains("Incomplete source coverage"));
                assert!(!report.contains("no issues found"));
                continue;
            }
            let parsed: Value = serde_json::from_str(&report).unwrap();
            let summary = match format {
                "agent" => &parsed["summary"],
                "sarif" => &parsed["runs"][0]["properties"],
                _ => {
                    assert_eq!(parsed["metrics"]["cache_hits"], usize::from(cached));
                    &parsed["metrics"]
                }
            };
            assert_eq!(summary["source_coverage"]["over_limit"], 1, "{format}");
            assert_eq!(summary["source_coverage"]["max_text_read_bytes"], 12);
            assert_eq!(summary["enforcement"], "block");
        }
    }
}

#[test]
fn checked_in_schema() {
    let expected = include_str!("../../../schemas/vetkit.config.schema.json");
    assert_eq!(run(Path::new("."), &["schema"], 0), expected);
}

#[test]
fn check_staged_reads_index_including_snippets() {
    let dir = project();
    let root = dir.path();
    let git = |args: &[&str]| {
        assert!(project_command("git")
            .current_dir(root)
            .args(args)
            .status()
            .unwrap()
            .success());
    };
    git(&["init", "-q"]);
    git(&["config", "core.autocrlf", "false"]);
    let name = "partial staged.py";
    let path = root.join(name);
    fs::write(&path, "breakpoint()\n").unwrap();
    git(&["add", "--", name]);
    let direct: Value = serde_json::from_str(&run(
        root,
        &["check", "--vcs", "none", "--format", "agent", name],
        1,
    ))
    .unwrap();
    fs::write(&path, "pass\n").unwrap();
    let check = || {
        let report = run(root, &["check", "--staged", "--format", "agent"], 1);
        let json: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(json["findings"], direct["findings"]);
        for field in ["source_coverage", "enforcement", "status"] {
            assert_eq!(json["summary"][field], direct["summary"][field]);
        }
        assert_eq!(json["findings"][0]["snippet"], "breakpoint()");
        assert_eq!(json["findings"][0]["file"], name);
    };
    check();
    run(root, &["fix", "--staged"], 2);
    run(root, &["check", "--staged", name], 2);
    assert_eq!(fs::read_to_string(&path).unwrap(), "pass\n");
    fs::remove_file(path).unwrap();
    check();
}

#[test]
fn baseline_diff_requires_full_confirmation_and_never_grows_allowances() {
    let dir = project();
    let root = dir.path();
    let old = r#"{"version":2,"fingerprints":{"a":2,"b":1,"gone":1}}"#;
    fs::write(root.join("old.json"), old).unwrap();
    fs::write(
        root.join("current.json"),
        r#"{"version":2,"fingerprints":{"a":1,"b":2,"new":1}}"#,
    )
    .unwrap();
    let mut args = vec![
        "baseline-diff",
        "old.json",
        "current.json",
        "--format",
        "json",
    ];
    let report: Value = serde_json::from_str(&run(root, &args, 1)).unwrap();
    assert_eq!(report["unseen"], serde_json::json!({"a":1,"gone":1}));
    assert!(report.get("resolved").is_none());
    args.extend(["--write-ratchet", "next.json"]);
    run(root, &args, 2);
    assert!(!root.join("next.json").exists());
    args.push("--complete");
    let report: Value = serde_json::from_str(&run(root, &args, 1)).unwrap();
    assert_eq!(report["resolved"], serde_json::json!({"a":1,"gone":1}));
    assert_eq!(report["introduced"], serde_json::json!({"b":1,"new":1}));
    let next: Value = serde_json::from_slice(&fs::read(root.join("next.json")).unwrap()).unwrap();
    assert_eq!(next["fingerprints"], serde_json::json!({"a":1,"b":1}));
    assert_eq!(next["fingerprints"], report["persistent"]);
    run(root, &args, 2);
    assert_eq!(fs::read_to_string(root.join("old.json")).unwrap(), old);
    fs::write(
        root.join("v1.json"),
        r#"{"version":1,"fingerprints":["a","b"]}"#,
    )
    .unwrap();
    run(
        root,
        &["baseline-diff", "next.json", "v1.json", "--complete"],
        0,
    );
}

#[test]
fn baseline_follows_a_line_shift_but_rejects_the_same_count_in_another_file() {
    let dir = project();
    let root = dir.path();
    let path = root.join("main.py");
    fs::write(&path, "breakpoint()\n").unwrap();
    run(
        root,
        &["check", "main.py", "--write-baseline", "base.json"],
        1,
    );
    fs::write(&path, "# shifted\nbreakpoint()\n").unwrap();
    run(root, &["check", "main.py", "--baseline", "base.json"], 0);
    fs::write(&path, "# fixed\n").unwrap();
    fs::write(root.join("other.py"), "breakpoint()\n").unwrap();
    run(root, &["check", "--baseline", "base.json"], 1);
}

#[test]
fn baseline_counts_duplicate_findings_and_loads_v1() {
    let dir = project();
    let root = dir.path();
    let path = root.join("main.py");
    fs::write(&path, "breakpoint()\n").unwrap();
    run(
        root,
        &["check", "main.py", "--write-baseline", "base.json"],
        1,
    );
    let args = [
        "check",
        "main.py",
        "--baseline",
        "base.json",
        "--format",
        "agent",
    ];
    run(root, &args, 0);
    fs::write(&path, "breakpoint()\nbreakpoint()\n").unwrap();
    let result: Value = serde_json::from_str(&run(root, &args, 1)).unwrap();
    assert_eq!(result["findings"].as_array().unwrap().len(), 1);
    assert_eq!(result["findings"][0]["line"], 2);
    let fingerprint = &result["findings"][0]["fingerprint"];
    let old = serde_json::json!({"version":1,"fingerprints":[fingerprint]});
    fs::write(root.join("base.json"), old.to_string()).unwrap();
    run(root, &args, 1);
}

fn rule(name: &str, pattern: &str, fix: &str) -> String {
    format!("id: test/{name}\nlanguage: Python\nseverity: error\nmessage: test\nrule:\n  pattern: '{pattern}'\nfix: '{fix}'\nvetkit:\n  safety: safe\n")
}

#[test]
fn rule_audit_reports_effective_controls_and_overrides_without_editing_sources() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[linters.yaml]\nuse_builtins=false\nrule_dirs=['base','team']\n",
    )
    .unwrap();
    for folder in ["base", "team", "tests"] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    fs::write(root.join("base/test.yaml"), rule("demo", "old()", "pass")).unwrap();
    fs::write(root.join("team/demo.yaml"), rule("demo", "trace()", "pass")).unwrap();
    let fixture = "# ruleid: test/demo\ntrace()\n# ok: test/demo\nother()\n";
    let source = root.join("tests/example.py");
    fs::write(&source, fixture).unwrap();
    let args = ["lint-rules", "tests", "--format", "json"];
    let result = run(root, &args, 0);
    assert_eq!(result, run(root, &args, 0));
    let report: Value = serde_json::from_str(&result).unwrap();
    let coverage = &report["rules"]["test/demo"];
    assert_eq!(
        coverage["origins"],
        serde_json::json!(["base/test.yaml", "team/demo.yaml"])
    );
    assert_eq!(coverage["positive"], 1);
    assert_eq!(coverage["negative"], 1);
    assert!(result.contains("rule-audit/override"));
    assert!(result.contains("rule-audit/untested-fix"));
    fs::write(
        root.join("tests/example.fixed.py"),
        fixture.replace("trace()", "pass"),
    )
    .unwrap();
    let golden = run(root, &args, 0);
    assert!(!golden.contains("untested-fix"), "{golden}");
    assert_eq!(fs::read_to_string(source).unwrap(), fixture);
    fs::write(
        root.join("tests/invalid.py"),
        "# ok: test/typo\nother()\n# ok: test/demo\n",
    )
    .unwrap();
    let bad = run(root, &args, 1);
    assert!(
        bad.contains("rule-audit/unknown") && bad.contains("rule-audit/dangling"),
        "{bad}"
    );
}

#[test]
fn rule_audit_distinguishes_inactive_controls_and_unwitnessed_alternatives() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[linters.yaml]\nuse_builtins=false\nrule_dirs=['rules']\n",
    )
    .unwrap();
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(root.join("rules/test.yaml"),"id: test/demo\nlanguage: Python\nseverity: warning\nmessage: test\nrule:\n  any:\n    - pattern: first()\n    - pattern: second()\n").unwrap();
    let source = root.join("rules/example.py");
    fs::write(&source, "# ruleid: test/demo\nfirst()\n").unwrap();
    fs::write(
        root.join("rules/other.rs"),
        "// ok: test/demo\nfn other() {}\n",
    )
    .unwrap();
    let first = run(root, &["lint-rules"], 0);
    assert!(
        first.contains("rule-audit/inactive") && first.contains("rule-audit/missing-negative"),
        "{first}"
    );
    assert!(
        first.contains("Removing any[2]") && !first.contains("Removing any[1]"),
        "{first}"
    );
    fs::write(
        &source,
        "# ruleid: test/demo\nfirst()\n# ruleid: test/demo\nsecond()\n# ok: test/demo\nthird()\n",
    )
    .unwrap();
    let second = run(root, &["lint-rules"], 0);
    assert!(
        !second.contains("branch-witness") && !second.contains("missing-negative"),
        "{second}"
    );
}

#[test]
fn rule_edits_and_deletions_invalidate_cache() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let path = root.join("rules/test.yaml");
    let args = ["check", "main.py"];
    fs::write(root.join("main.py"), "report(1)\n").unwrap();
    fs::write(&path, rule("test", "other($A)", "pass")).unwrap();
    run(root, &args, 0);
    fs::write(&path, rule("test", "report($A)", "pass")).unwrap();
    run(root, &args, 1);
    run(root, &["check", "main.py", "--no-cache"], 1);
    fs::remove_file(path).unwrap();
    run(root, &args, 0);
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
    for yaml in [
        format!("{first}---\n{second}"),
        rule("bad", "report($A)", "x = )"),
    ] {
        fs::write(&path, yaml).unwrap();
        run(root, &["fix", "main.py"], 2);
        assert_eq!(fs::read_to_string(&src).unwrap(), original);
    }
}

#[test]
fn default_fix_preserves_multiline_literals_and_debug_expressions() {
    let dir = project();
    let root = dir.path();
    for (name, original) in [
        (
            "main.py",
            "msg = \"\"\"first  \nsecond\"\"\"\nx = breakpoint()\n",
        ),
        (
            "main.rs",
            "fn main(){let pair=dbg!(1,2);let x=2 * dbg!(1 + 2);}\n",
        ),
        ("main.ts", "if (active) debugger; else go();\n"),
    ] {
        fs::write(root.join(name), original).unwrap();
        run(root, &["fix", name], 0);
        assert_eq!(fs::read_to_string(root.join(name)).unwrap(), original);
    }
}

#[test]
fn config_diamonds_are_valid_but_cycles_typos_and_invalid_metadata_fail() {
    let dir = project();
    let root = dir.path();
    let config = root.join("vetkit.toml");
    fs::write(&config, "extends = ['a.toml','b.toml']\n").unwrap();
    for name in ["a.toml", "b.toml"] {
        fs::write(root.join(name), "extends = ['base.toml']\n").unwrap();
    }
    fs::write(root.join("base.toml"), "").unwrap();
    run(root, &["rules"], 0);
    fs::write(root.join("base.toml"), "extends = ['./a.toml']\n").unwrap();
    run(root, &["rules"], 2);
    fs::write(&config, "[policy]\nunknown_field = true\n").unwrap();
    run(root, &["rules"], 2);
    fs::write(&config, "").unwrap();
    run(root, &["test-rules", "missing"], 2);
    run(root, &["check", "missing.py"], 2);
    fs::create_dir(root.join("rules")).unwrap();
    let bad = rule("bad", "report($A)", "pass") + "  confidence: invalid\n";
    fs::write(root.join("rules/bad.yaml"), bad).unwrap();
    run(root, &["rules"], 2);
}
