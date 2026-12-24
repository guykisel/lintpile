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

fn run(root: &Path, args: &[&str], code: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_vetkit"))
        .current_dir(root)
        .args(args)
        .output()
        .expect("run vetkit");
    assert_eq!(output.status.code(), Some(code), "{args:?} {output:?}");
    String::from_utf8(output.stdout).expect("UTF-8 report")
}

#[test]
fn checked_in_schema() {
    let expected = include_str!("../../../schemas/vetkit.config.schema.json");
    assert_eq!(run(Path::new("."), &["schema"], 0), expected);
}

#[test]
fn suppressions_require_comments_during_check_and_fix() {
    let dir = project();
    let root = dir.path();
    let path = root.join("main.py");
    let literals = "msg = '# vetkit-ignore-file[*]'\nmore = '''\n# vetkit-ignore-file[*]\n'''\n";
    let ignored = "breakpoint()  # vetkit-ignore[smells/python-breakpoint]\n# vetkit-ignore-next-line[*]\nbreakpoint()\n";
    fs::write(&path, format!("{literals}{ignored}breakpoint()\n")).unwrap();
    let report = run(root, &["check", "main.py", "--format", "agent"], 1);
    let json: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(json["findings"].as_array().unwrap().len(), 1);
    fs::write(&path, format!("{literals}{ignored}pass")).unwrap();
    run(root, &["fix", "main.py"], 0);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{literals}{ignored}pass\n")
    );
    fs::write(&path, "# vetkit-ignore-file[*]\nbreakpoint()\n").unwrap();
    run(root, &["check", "main.py"], 0);
}

#[test]
fn rust_raw_strings_and_block_comments_are_distinct() {
    let dir = project();
    let root = dir.path();
    let path = root.join("main.rs");
    let source = "const TEXT: &str = r#\"\n// vetkit-ignore-file[*]\n\"#;";
    fs::write(&path, source).unwrap();
    assert!(
        run(root, &["check", "main.rs", "--format", "agent"], 0).contains("files/final-newline")
    );
    fs::write(
        &path,
        format!("/*\n vetkit-ignore-file[files/final-newline]\n*/\n{source}"),
    )
    .unwrap();
    assert!(
        !run(root, &["check", "main.rs", "--format", "agent"], 0).contains("files/final-newline")
    );
}

fn init_git(root: &Path) -> impl Fn(&[&str]) + '_ {
    let git = move |args: &[&str]| {
        assert!(Command::new("git")
            .current_dir(root)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .args(args)
            .status()
            .expect("run Git in temporary project")
            .success());
    };
    git(&["init", "-q"]);
    git(&["config", "core.autocrlf", "false"]);
    git
}

#[cfg(feature = "arch")]
#[test]
fn selecting_a_dependency_target_includes_its_boundary_violation() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("vetkit.toml"),
        "[[linters.arch.boundaries]]\nfrom = 'A'\nforbid = ['B']\n",
    )
    .unwrap();
    fs::write(
        root.join("A.asmdef"),
        "{\"name\":\"A\",\"references\":[\"B\"]}\n",
    )
    .unwrap();
    fs::write(root.join("B.asmdef"), "{\"name\":\"B\"}\n").unwrap();
    let report = run(root, &["check", "B.asmdef", "--format", "agent"], 1);
    let json: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(json["findings"][0]["rule_id"], "arch/forbidden-dependency");
    assert_eq!(json["findings"][0]["related"][0]["file"], "B.asmdef");
}

#[cfg(feature = "arch")]
#[test]
fn scoped_cycles_use_unchanged_manifests_and_filter_unrelated_findings() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    for (name, dep) in [("A", "B"), ("B", "X"), ("C", "D"), ("D", "C")] {
        fs::write(
            root.join(format!("{name}.asmdef")),
            format!("{{\"name\":\"{name}\",\"references\":[\"{dep}\"]}}\n"),
        )
        .unwrap();
    }
    git(&["add", "*.asmdef", "vetkit.toml"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "fixture",
    ]);
    fs::write(
        root.join("B.asmdef"),
        "{\"name\":\"B\",\"references\":[\"A\"]}\n",
    )
    .unwrap();
    let full = run(root, &["check", "--no-cache"], 1);
    assert_eq!(
        full.matches("circular dependency cycle detected").count(),
        2,
        "{full}"
    );
    let check = |scope| {
        let report = run(root, &["check", scope, "--format", "agent"], 1);
        let json: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(json["findings"].as_array().unwrap().len(), 1, "{report}");
        assert_eq!(json["findings"][0]["file"], "A.asmdef");
        assert_eq!(json["summary"]["files_scanned"], 1, "{report}");
        assert!(report.contains("arch/no-circular-dependencies"));
    };
    check("B.asmdef");
    check("B.asmdef");
    check("--changed");
    git(&["add", "B.asmdef"]);
    fs::write(root.join("A.asmdef"), "{\"name\":\"A\"}\n").unwrap();
    check("--staged");
    run(root, &["check", "B.asmdef"], 0);
}

#[test]
fn check_staged_reads_index_including_snippets() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let name = "partial staged.py";
    let path = root.join(name);
    fs::write(&path, "breakpoint()\n").unwrap();
    git(&["add", "--", name]);
    fs::write(&path, "pass\n").unwrap();
    let check = || {
        let report = run(root, &["check", "--staged", "--format", "agent"], 1);
        let json: Value = serde_json::from_str(&report).unwrap();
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
