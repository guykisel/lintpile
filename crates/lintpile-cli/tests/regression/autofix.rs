use std::fs;

use serde_json::Value;

use super::{project, rule, run, run_json};

fn namesakes() -> tempfile::TempDir {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).expect("create rule directory");
    fs::write(root.join("rules/test.yaml"), rule("fold", "1 + 0", "1")).expect("write safe rule");
    fs::create_dir(root.join("sub")).expect("create invocation directory");
    fs::write(root.join("example.py"), "base = 1 + 0\n").expect("write root namesake");
    fs::write(root.join("sub/example.py"), "# Café\ngame = 1 + 0\n").expect("write child source");
    dir
}

#[test]
fn explicit_targets_check_from_invocation_directory() {
    let dir = namesakes();
    let root = dir.path();
    let sub = root.join("sub");
    let check = |cwd: &std::path::Path, args: &[&str]| {
        let mut command = vec!["check", "--format", "json", "--no-cache"];
        command.extend_from_slice(args);
        let report = run_json(cwd, &command, 1);
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["rule_id"] == "test/fold")
            .map(|d| d["location"]["path"].as_str().unwrap().replace('\\', "/"))
            .collect::<Vec<_>>()
    };
    let child = ["sub/example.py"];
    assert_eq!(check(root, &[child[0]]), child);
    assert_eq!(check(&sub, &[]), ["example.py", child[0]]);
    let absolute = sub.join("example.py");
    assert_eq!(check(&sub, &[absolute.to_str().unwrap()]), child);
    for path in ["example.py", "./example.py", ".", "./"] {
        assert_eq!(check(&sub, &["--", path]), child, "{path}");
    }
    for path in ["example.py", absolute.to_str().unwrap()] {
        assert_eq!(check(&sub, &["--config", "../lintpile.toml", path]), child);
    }
    assert_eq!(check(&sub, &["../example.py"]), ["example.py"]);
    fs::remove_file(root.join("example.py")).unwrap();
    assert_eq!(check(&sub, &["example.py"]), child);
    for cwd in [root, &sub] {
        fs::create_dir(cwd.join("tools")).unwrap();
        fs::copy(&absolute, cwd.join("tools/a.py")).unwrap();
    }
    assert_eq!(check(&sub, &["tools"]), ["sub/tools/a.py"]);
}

#[test]
fn explicit_targets_preview_and_write_only_the_selected_namesake() {
    let dir = namesakes();
    let root = dir.path();
    let sub = root.join("sub");
    let base = root.join("example.py");
    let game = sub.join("example.py");
    let original = "# Café\ngame = 1 + 0\n";
    let assert_bytes = |expected: &str| {
        assert_eq!(fs::read(&base).unwrap(), b"base = 1 + 0\n");
        assert_eq!(fs::read(&game).unwrap(), expected.as_bytes());
    };
    for path in ["./example.py", "."] {
        fs::write(&game, original).unwrap();
        let diff = run(&sub, &["fix", "--diff", "--", path], 0);
        assert!(diff.contains("+++ b/sub/example.py\n"), "{diff}");
        assert!(diff.contains("-game = 1 + 0\n+game = 1\n"), "{diff}");
        assert!(!diff.contains("base ="), "{diff}");
        assert_bytes(original);
        for _ in 0..2 {
            run(&sub, &["fix", "--", path], 0);
            assert_bytes("# Café\ngame = 1\n");
        }
    }
    fs::write(&game, original).unwrap();
    run(&sub, &["fix", "example.py", "missing.py"], 2);
    assert_bytes(original);
    fs::remove_file(&game).unwrap();
    run(&sub, &["fix", "example.py"], 2);
    assert_eq!(fs::read(base).unwrap(), b"base = 1 + 0\n");
    assert!(!game.exists());
}

#[test]
fn read_only_refusal_keeps_earlier_writes_and_stops_before_later_files() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(root.join("rules/test.yaml"), rule("fold", "1 + 0", "1")).unwrap();
    let files = ["a.py", "b.py", "c.py"].map(|name| root.join(name));
    let original = b"value = 1 + 0\n";
    let fixed = b"value = 1\n";
    for path in &files {
        fs::write(path, original).unwrap();
    }
    let permissions = fs::metadata(&files[1]).unwrap().permissions();
    let mut locked = permissions.clone();
    locked.set_readonly(true);
    fs::set_permissions(&files[1], locked).unwrap();
    let preview = run(root, &["fix", "--diff"], 0);
    for path in &files {
        assert_eq!(fs::read(path).unwrap(), original);
    }
    let args = ["fix", "--format", "agent"];
    let report = run_json(root, &args, 2);
    fs::set_permissions(&files[1], permissions).unwrap();
    for name in ["a.py", "b.py", "c.py"] {
        assert!(preview.contains(&format!("+++ b/{name}\n")), "{preview}");
    }
    assert_eq!(report["summary"]["files"], 1);
    assert_eq!(report["files"][0]["file"], "a.py");
    assert_eq!(report["summary"]["refused"], 1);
    let refusal = &report["notices"][0];
    assert_eq!(refusal["file"], "b.py");
    assert_eq!(refusal["action"], "refused");
    assert_eq!(refusal["reason"], "read_only");
    assert_eq!(fs::read(&files[0]).unwrap(), fixed);
    assert_eq!(fs::read(&files[1]).unwrap(), original);
    assert_eq!(fs::read(&files[2]).unwrap(), original);

    let resumed = run_json(root, &args, 0);
    assert_eq!(resumed["summary"]["files"], 2);
    assert_eq!(run(root, &["fix", "--diff"], 0), "");
    for path in &files {
        assert_eq!(fs::read(path).unwrap(), fixed);
    }
}

#[test]
fn exact_bytes_require_opt_in_even_for_source_extensions() {
    let dir = project();
    let root = dir.path();
    let path = root.join("embedded.rs");
    let input = "\u{feff}// é\r\nfn demo() {}";
    fs::write(&path, input).unwrap();
    let report = run_json(root, &["fix", "--format", "agent", "embedded.rs"], 0);
    assert_eq!(report["summary"]["edits"], 0);
    assert_eq!(
        report["notices"][0]["rule_ids"],
        serde_json::json!(["files/final-newline", "files/line-endings", "files/no-bom"])
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), input);
    run(root, &["fix", "--unsafe-fixes", "embedded.rs"], 0);
    assert_eq!(fs::read_to_string(&path).unwrap(), "// é\nfn demo() {}\n");
    assert_eq!(
        run(root, &["fix", "--unsafe-fixes", "--diff", "embedded.rs"], 0),
        ""
    );
}

#[test]
fn golden_companions_must_distinguish_edits_from_preservation() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("tests")).unwrap();
    fs::create_dir(root.join("rules")).unwrap();
    let source = root.join("tests/example.py");
    let fixed = root.join("tests/example.fixed.py");
    let unchanged = root.join("tests/example.unchanged.py");
    let input = "# ruleid: test/demo\ntrace()\n";
    let yaml = root.join("rules/test.yaml");
    let safe = rule("demo", "trace()", "pass");
    fs::write(&yaml, safe.replace("safety: safe", "safety: unsafe")).unwrap();
    fs::write(&source, input).unwrap();
    fs::write(&fixed, input).unwrap();
    let args = ["test-rules", "tests"];
    run(root, &args, 1);
    fs::write(&unchanged, input).unwrap();
    run(root, &args, 1);
    fs::remove_file(&fixed).unwrap();
    let result = run(root, &args, 0);
    assert!(
        result.contains("0 transformation(s), 1 unchanged check(s)"),
        "{result}"
    );
    fs::write(&yaml, safe).unwrap();
    run(root, &args, 1);
    fs::write(&unchanged, input.replace("trace()", "pass")).unwrap();
    run(root, &args, 1);
    fs::rename(&unchanged, &fixed).unwrap();
    run(root, &args, 0);
    assert_eq!(fs::read_to_string(source).unwrap(), input);
}

#[test]
fn golden_credit_requires_a_safe_change_from_each_rule() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[linters.yaml]\nuse_builtins=false\nrule_dirs=['rules']\n",
    )
    .unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    fs::create_dir(root.join("rules")).unwrap();
    let source = root.join("tests/example.py");
    let fixed = root.join("tests/example.fixed.py");
    let trace = rule("trace", "trace()", "pass");
    let warn = rule("warn", "warn($A)", "warn(0)");
    let fixture = "# ruleid: test/trace\ntrace()\n# ruleid: test/warn\nwarn(7)\n# ok: test/trace, test/warn\nother()\n";
    let first = fixture.replace("trace()", "pass");
    let both = first.replace("warn(7)", "warn(0)");
    let check = |code, trace_credit: bool, warn_credit: bool| {
        let result = run(root, &["lint-rules", "tests", "--format", "json"], code);
        let report: Value = serde_json::from_str(&result).unwrap();
        for (id, credit) in [("test/trace", trace_credit), ("test/warn", warn_credit)] {
            let rule = &report["rules"][id];
            assert_eq!(rule["positive"], 1, "{result}");
            assert_eq!(rule["negative"], 1, "{result}");
            assert_eq!(rule["golden"], credit, "{result}");
            let warned = report["findings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["code"] == "rule-audit/untested-fix" && f["rule_id"] == id);
            assert_eq!(warned, !credit, "{result}");
        }
    };

    let trace_yaml = root.join("rules/trace.yaml");
    fs::write(&trace_yaml, &trace).unwrap();
    let yaml = root.join("rules/warn.yaml");
    fs::write(&yaml, &warn).unwrap();
    fs::write(&fixed, &both).unwrap();
    // Only trace changes bytes when the argument is already normalized.
    fs::write(&source, fixture.replace("warn(7)", "warn(0)")).unwrap();
    check(0, true, false);
    fs::write(&source, fixture).unwrap();
    check(0, true, true);
    // A failed companion cannot give either rule credit.
    fs::write(&fixed, first).unwrap();
    check(1, false, false);
    fs::write(&yaml, warn.replace("safety: safe", "safety: unsafe")).unwrap();
    check(0, true, false);

    fs::remove_file(&fixed).unwrap();
    fs::write(&trace_yaml, trace.replace("safety: safe", "safety: unsafe")).unwrap();
    fs::write(root.join("tests/example.unchanged.py"), fixture).unwrap();
    check(0, false, false);
    assert_eq!(fs::read_to_string(source).unwrap(), fixture);
}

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
    let original = "report(1)\n";
    fs::write(&path, original).unwrap();
    let diff = run(root, &["fix", "--diff", "main.py"], 0);
    assert_eq!(
        diff,
        "--- a/main.py\n+++ b/main.py\n@@ -1 +1 @@\n-report(1)\n+done(1)\n"
    );
    assert_eq!(
        diff,
        run(root, &["fix", "--dry-run", "--diff", "main.py"], 0)
    );
    let report = run_json(
        root,
        &["fix", "--dry-run", "--format", "agent", "main.py"],
        0,
    );
    assert_eq!(report["schema_version"], "lintpile.fix.v1");
    assert_eq!(report["dry_run"], true);
    assert_eq!(report["files"][0]["diff"], diff);
    assert_eq!(report["files"][0]["passes"], 2);
    assert_eq!(report["notices"][0]["action"], "deferred");
    assert_eq!(report["notices"][0]["reason"], "overlapping_edits");
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let applied = run_json(root, &["fix", "--format", "agent", "main.py"], 0);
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
    let report = run_json(root, &["fix", "--format", "agent", "--diff", "main.py"], 0);
    assert_eq!(report["notices"][0]["action"], "skipped");
    assert_eq!(report["notices"][0]["reason"], "unsafe_fix");
    assert_eq!(report["notices"][0]["rule_ids"][0], "test/risky");
    let sarif = run_json(root, &["check", "--format", "sarif", "main.py"], 1);
    let result = &sarif["runs"][0]["results"][0];
    assert_eq!(result["ruleId"], "test/risky");
    assert!(result.get("fixes").is_none(), "{result}");
    assert_eq!(report["summary"]["files"], 0);
    assert!(run(root, &["fix", "--diff", "--unsafe-fixes", "main.py"], 0).contains("+other(1)"));
    assert_eq!(fs::read_to_string(path).unwrap(), "report(1)\n");
}

#[test]
fn satisfied_normalization_does_not_block_a_competing_fix() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let src = root.join("main.py");
    let args = ["fix", "--format", "agent", "main.py"];
    // Same final bytes, but only actual normalization should cost an extra pass.
    for (input, a, b, passes) in [
        ("report(1)\n", "report", "other", 1),
        ("report(1)\n", "other", "report", 1),
        ("report( 1 )\n", "report", "other", 2),
    ] {
        let first = rule("a", "report($A)", &format!("{a}($A)"));
        let second = rule("b", "report($A)", &format!("{b}($A)"));
        fs::write(
            root.join("rules/test.yaml"),
            format!("{first}---\n{second}"),
        )
        .unwrap();
        fs::write(&src, input).unwrap();
        let check = run_json(root, &["check", "--format", "agent", "main.py"], 1);
        assert_eq!(check["findings"].as_array().unwrap().len(), 2);
        assert_eq!(fs::read(&src).unwrap(), input.as_bytes());
        let report = run_json(root, &args, 0);
        assert_eq!(fs::read(&src).unwrap(), b"other(1)\n");
        assert_eq!(report["files"][0]["passes"], passes);
        assert_eq!(report["notices"].as_array().unwrap().len(), passes - 1);
        let again = run_json(root, &args, 0);
        assert_eq!(again["summary"]["edits"], 0);
        assert_eq!(again["files"], serde_json::json!([]));
        assert_eq!(fs::read(&src).unwrap(), b"other(1)\n");
    }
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
        let report = run_json(
            root,
            &[
                "fix",
                "--dry-run",
                "--unsafe-fixes",
                "--format",
                "agent",
                "main.py",
                "other.py",
            ],
            2,
        );
        assert_eq!(report["notices"][0]["action"], "refused");
        assert_eq!(report["notices"][0]["reason"], reason);
        if reason == "oscillation" {
            assert_eq!(
                report["notices"][0]["message"],
                "Rewrite returns to initial state; selected rules by pass: 1: test/a; 2: test/b"
            );
        } else {
            assert!(!report["notices"][0]["message"]
                .as_str()
                .unwrap()
                .contains("selected rules"));
        }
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
fn oscillation_trace_excludes_setup_and_skipped_rules() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let yaml = [
        rule("setup", "start($A)", "report($A)"),
        rule("a", "report($A)", "other($A)"),
        rule("b", "other($A)", "report($A)"),
        rule("skip", "report($A)", "pass").replace("safety: safe", "safety: unsafe"),
    ]
    .join("---\n");
    fs::write(root.join("rules/test.yaml"), yaml).unwrap();
    let src = root.join("main.py");
    fs::write(&src, "start(42)\n").unwrap();
    let report = run_json(root, &["fix", "--format", "agent", "main.py"], 2);
    let notices = report["notices"].as_array().unwrap();
    assert_eq!(notices[0]["action"], "skipped");
    let refusal = notices.last().unwrap();
    assert_eq!(
        refusal["message"],
        "Rewrite returns to state after pass 1; selected rules by pass: 2: test/a; 3: test/b"
    );
    assert_eq!(refusal["rule_ids"], serde_json::json!(["test/b"]));
    assert_eq!(fs::read(&src).unwrap(), b"start(42)\n");
}

#[test]
fn dry_run_skips_telemetry_and_reports_staged_errors() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[telemetry]\nenabled = true\njsonl_path = 'metrics.jsonl'\n",
    )
    .unwrap();
    fs::write(root.join("sample.py"), "x = 1").unwrap();
    let diff = run(root, &["fix", "--diff", "--unsafe-fixes", "sample.py"], 0);
    assert!(diff.contains("\\ No newline at end of file\n+x = 1"));
    assert!(!root.join("metrics.jsonl").exists());
    let error = run_json(
        root,
        &["fix", "--format", "agent", "--dry-run", "--staged"],
        2,
    );
    assert!(error["error"]
        .as_str()
        .unwrap()
        .contains("staged files are read-only"));
    assert_eq!(fs::read_to_string(root.join("sample.py")).unwrap(), "x = 1");
}

#[test]
fn yaml_fix_safety_depends_on_comments_in_each_edit() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("identity.yaml"),
        "id: test/identity
language: Rust
severity: warning
message: simplify
rule:
  pattern: std::convert::identity($A)
fix: '($A)'
lintpile:
  safety: safe
",
    )
    .unwrap();
    let path = root.join("demo.rs");
    let input = concat!(
        "fn demo(x: i32) {\n",
        "    let a = /* é */std::convert::identity(x)/* ok */;\n",
        "    let b = std::convert::identity(/* keep */ x);\n",
        "    let c = std::convert::identity(x /* keep */);\n",
        "    let d = std::convert::identity(// keep\r\n        x);\n",
        "    let e = std::convert::identity(\"/* literal */\");\n",
        "    let f = std::convert::identity(x + /* nested */ 1);\n",
        "}\n",
    );
    fs::write(&path, input).unwrap();
    let report = run_json(
        root,
        &[
            "--rule",
            "identity.yaml",
            "check",
            "--format",
            "json",
            "demo.rs",
        ],
        0,
    );
    assert_eq!(fs::read(&path).unwrap(), input.as_bytes());
    let fixes: Vec<_> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["rule_id"] == "test/identity")
        .map(|d| d["fix"]["safety"].as_str().unwrap())
        .collect();
    assert_eq!(
        fixes,
        ["safe", "unsafe", "unsafe", "unsafe", "safe", "unsafe"]
    );
    let expected = input
        .replace("std::convert::identity(x)/* ok */", "(x)/* ok */")
        .replace(
            "std::convert::identity(\"/* literal */\")",
            "(\"/* literal */\")",
        );
    for _ in 0..2 {
        run(root, &["--rule", "identity.yaml", "fix", "demo.rs"], 0);
        assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
    }
}

#[test]
fn golden_mismatch_reports_the_first_byte_without_dumping_files() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("tests")).unwrap();
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(
        root.join("rules/test.yaml"),
        rule("demo", "trace()", "pass"),
    )
    .unwrap();
    let source = root.join("tests/example.py");
    let fixed = root.join("tests/example.fixed.py");
    let input = "# é\r\n# ruleid: test/demo\r\ntrace()\r\n";
    fs::write(&source, input).unwrap();
    let actual = input.replace("trace()", "pass");
    let args = ["test-rules", "tests"];
    for (golden, detail) in [
        (
            actual.replace("\r\n", "\n"),
            r"byte offset 4: expected '\n' (30 bytes), actual '\r' (33 bytes)",
        ),
        (
            actual.trim_end().to_owned(),
            r"byte offset 31: expected EOF (31 bytes), actual '\r' (33 bytes)",
        ),
        (
            format!("{actual}\n"),
            r"byte offset 33: expected '\n' (34 bytes), actual EOF (33 bytes)",
        ),
        (
            actual.replace("pass", "print()"),
            "byte offset 28: expected 'r' (36 bytes), actual 'a' (33 bytes)",
        ),
    ] {
        fs::write(&fixed, &golden).unwrap();
        let output = super::command(root).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(1));
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(detail), "{error}");
        assert!(!error.contains("ruleid:"), "{error}");
        assert_eq!(fs::read_to_string(&source).unwrap(), input);
        assert_eq!(fs::read_to_string(&fixed).unwrap(), golden);
    }
    fs::write(&fixed, &actual).unwrap();
    run(root, &args, 0);
    assert_eq!(fs::read_to_string(source).unwrap(), input);
    assert_eq!(fs::read_to_string(fixed).unwrap(), actual);
}

#[test]
fn sarif_offers_only_the_safe_match_even_with_shared_fingerprints() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("fold.yaml"),
        "id: test/fold
language: JavaScript
severity: error
message: fold literal
rule:
  pattern: '1 + 0'
fix:
  template: '1'
  expandStart: {kind: comment, stopBy: neighbor}
lintpile:
  safety: safe
",
    )
    .unwrap();
    let path = root.join("bake.js");
    // Only the expanded edit sees the comment. Swap it without moving either match.
    for (first, second, safe) in [("/*cue*/", "       ", 1), ("       ", "/*cue*/", 0)] {
        let input = format!("// 🎮\nconst frame = {first}1 + 0;\nconst track = {second}1 + 0;\n");
        fs::write(&path, &input).unwrap();
        let report = run_json(
            root,
            &[
                "--rule",
                "fold.yaml",
                "check",
                "--format",
                "sarif",
                "bake.js",
            ],
            1,
        );
        let results = report["runs"][0]["results"].as_array().unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(
            results[0]["partialFingerprints"]["lintpile/v1"]
                .as_str()
                .unwrap(),
            results[1]["partialFingerprints"]["lintpile/v1"]
                .as_str()
                .unwrap()
        );
        for (result, start) in results.iter().zip([29, 57]) {
            assert_eq!(result["ruleId"], "test/fold");
            assert_eq!(
                result["locations"][0]["physicalLocation"]["region"]["byteOffset"],
                start
            );
        }
        assert!(results[1 - safe].get("fixes").is_none(), "{results:?}");
        let start = [29, 57][safe];
        let fixes = results[safe]["fixes"].as_array().unwrap();
        assert_eq!(fixes.len(), 1);
        assert_eq!(
            fixes[0]["artifactChanges"],
            serde_json::json!([{
                "artifactLocation": {"uri": "bake.js"},
                "replacements": [{
                    "deletedRegion": {"byteOffset": start, "byteLength": 5},
                    "insertedContent": {"text": "1"}
                }]
            }])
        );
        assert_eq!(fs::read(&path).unwrap(), input.as_bytes());
        let mut expected = input;
        expected.replace_range(start..start + 5, "1");
        for _ in 0..2 {
            run(root, &["--rule", "fold.yaml", "fix", "bake.js"], 0);
            assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
        }
    }
}

fn assert_selected_alias(directory: &str, file: &str) {
    let dir = namesakes();
    let root = dir.path();
    let path = root.join("sub/example.py");
    let original = fs::read(&path).expect("read original");
    let config = |filter: &str| {
        fs::write(
            root.join("lintpile.toml"),
            format!("[workspace]\nvcs='none'\n{filter}\n[policy]\nfail_on_categories=[]\n"),
        )
        .expect("configure workspace filter");
    };
    let check = |paths: &[&str], code| {
        let mut args = vec!["check", "--no-cache", "--format", "json"];
        args.extend(paths);
        let report = run_json(root, &args, code);
        assert_eq!(report["metrics"]["files_scanned"], code);
        report["diagnostics"].clone()
    };
    config("include=['sub/**']");
    let direct = check(&["sub/example.py"], 1);
    assert_eq!(check(&[file], 1), direct);
    assert_eq!(check(&[directory], 1), direct);
    assert_eq!(check(&[file, "sub/example.py", directory], 1), direct);
    config("exclude=['sub/**']");
    for alias in [directory, file] {
        check(&[alias], 0);
        run(root, &["fix", alias], 0);
        assert_eq!(fs::read(&path).expect("read excluded file"), original);
    }
    config("");
    run(root, &["fix", "--diff", file], 0);
    assert_eq!(fs::read(&path).expect("read previewed file"), original);
    for _ in 0..2 {
        run(root, &["fix", file], 0);
        assert_eq!(
            fs::read(&path).expect("read edited file"),
            "# Café\ngame = 1\n".as_bytes()
        );
        let entry = fs::read_dir(root.join("sub"))
            .expect("list selected directory")
            .next()
            .expect("find selected entry")
            .expect("read entry");
        assert_eq!(entry.file_name(), "example.py");
    }
}

#[test]
fn explicit_parent_aliases_share_selection_and_edits() {
    assert_selected_alias("rules/../sub", "rules/../sub/example.py");
}

#[cfg(windows)]
#[test]
fn explicit_windows_aliases_preserve_stored_names() {
    if namesakes().path().join("SUB/EXAMPLE.py").exists() {
        assert_selected_alias("SUB", "SUB/EXAMPLE.py");
    }
}

#[test]
fn explicit_paths_never_collapse_a_directory_link_before_parent() {
    let dir = namesakes();
    let root = dir.path();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("sub"), root.join("link")).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd")
        .current_dir(root)
        .args(["/d", "/c", "mklink", "/J", "link", "sub"])
        .output()
        .unwrap()
        .status
        .success());
    #[cfg(windows)]
    {
        run(root, &["fix", "link"], 0);
        assert_eq!(
            fs::read(root.join("sub/example.py")).unwrap(),
            "# Café\ngame = 1 + 0\n".as_bytes()
        );
    }
    run(root, &["fix", "link/../example.py"], 2);
    assert_eq!(
        fs::read(root.join("example.py")).unwrap(),
        b"base = 1 + 0\n"
    );
}

#[test]
fn explicit_paths_require_real_directories_before_parent_steps() {
    let dir = namesakes();
    let root = dir.path();
    for path in [
        "missing/../example.py",
        "example.py/../example.py",
        "example.py/",
    ] {
        run(root, &["fix", path], 2);
        assert_eq!(
            fs::read(root.join("example.py")).unwrap(),
            b"base = 1 + 0\n"
        );
    }
}

#[cfg(windows)]
#[test]
fn named_streams_survive_safe_and_opt_in_fixes() {
    let dir = namesakes();
    let root = dir.path();
    fs::write(root.join("lintpile.toml"), "[workspace]\nvcs='none'\n").unwrap();
    let file = root.join("example.py");
    let note = root.join("example.py:asset-note");
    let revision = root.join("example.py:revision");
    let secret = "雪-private";
    if let Err(error) = fs::write(&note, secret) {
        // The temporary volume may not support named data streams.
        assert!(
            matches!(error.raw_os_error(), Some(1 | 50 | 123)),
            "{error}"
        );
        eprintln!("named streams unavailable on fixture volume: {error}");
        return;
    }
    assert_eq!(fs::read(&note).unwrap(), secret.as_bytes());
    fs::write(&revision, [0, 255, 1]).unwrap();
    for (input, opt_in) in [
        ("base = 1 + 0\n", None),
        ("base = 1", Some("--unsafe-fixes")),
    ] {
        fs::write(&file, input).unwrap();
        let intact = || {
            assert_eq!(fs::read(&file).unwrap(), input.as_bytes());
            assert_eq!(fs::read(&note).unwrap(), secret.as_bytes());
            assert_eq!(fs::read(&revision).unwrap(), [0, 255, 1]);
        };
        intact();
        let mut args = vec!["fix", "--format", "agent", "example.py"];
        args.extend(opt_in);
        args.push("--diff");
        let preview = run_json(root, &args, 0);
        assert_eq!(preview["summary"]["edits"], 1);
        intact();
        args.pop();
        for _ in 0..2 {
            let report = run_json(root, &args, 2);
            intact();
            assert_eq!(report["summary"]["refused"], 1);
            assert_eq!(report["summary"]["edits"], 0);
            let notice = &report["notices"][0];
            assert_eq!(notice["reason"], "write_failed");
            assert!(notice["message"]
                .as_str()
                .unwrap()
                .contains("named data stream"));
            assert!(!report.to_string().contains(secret));
        }
    }
    fs::write(&file, "base = 1\n").unwrap();
    let noop = run_json(root, &["fix", "--format", "agent", "example.py"], 0);
    assert_eq!(noop["summary"]["edits"], 0);
    assert_eq!(fs::read(note).unwrap(), secret.as_bytes());
    assert_eq!(fs::read(revision).unwrap(), [0, 255, 1]);
}

#[test]
fn dialogue_renames_preserve_literal_bytes_per_match() {
    use std::fmt::Write;
    for (lang, file, start, quote, end) in [
        ("Python", "scene.py", "def scene():", "\"\"\"", ""),
        ("JavaScript", "scene.js", "function scene() {", "`", "}"),
    ] {
        let dir = project();
        let root = dir.path();
        let path = root.join(file);
        let yaml = format!(
            "id: game/rename
language: {lang}
severity: warning
message: Rename
rule:
  pattern: old($TEXT)
fix: 'new_api($TEXT)'
lintpile:
  safety: safe
"
        );
        fs::write(root.join("rename.yaml"), yaml).unwrap();
        for nl in ["\n", "\r\n"] {
            let mut input = format!("{start}{nl}");
            let mut expected = input.clone();
            let mut matches = Vec::new();
            // At 508..512 bytes the renderer sees different line starts
            // for the call and its argument. Include a multibyte prefix.
            for (column, spaces, safe) in [
                (4, 0, false),
                (4, 2, false),
                (4, 4, true),
                (4, 8, true),
                (507, 4, true),
                (508, 4, false),
                (511, 4, false),
                (512, 4, true),
            ] {
                let prefix = if column == 4 {
                    "    ".to_owned()
                } else {
                    format!("    'é';{}", " ".repeat(column - 9))
                };
                let call = format!("old({quote}one{nl}{}two{quote})", " ".repeat(spaces));
                let rename = call.replace("old", "new_api");
                let (golden, rendered) = if safe {
                    (rename.clone(), rename)
                } else {
                    (call.clone(), rename.replace(nl, &format!("{nl}    ")))
                };
                matches.push((input.len() + prefix.len(), call.len(), safe, rendered));
                write!(input, "{prefix}{call}{nl}").unwrap();
                write!(expected, "{prefix}{golden}{nl}").unwrap();
            }
            write!(input, "{end}{nl}").unwrap();
            write!(expected, "{end}{nl}").unwrap();
            fs::write(&path, &input).unwrap();
            assert_rename_proposals(root, file, matches);
            run(root, &["--rule", "rename.yaml", "fix", "--diff", file], 0);
            assert_eq!(fs::read(&path).unwrap(), input.as_bytes());
            for _ in 0..2 {
                run(root, &["--rule", "rename.yaml", "fix", file], 0);
                assert_eq!(fs::read_to_string(&path).unwrap(), expected);
            }
        }
    }
}

fn assert_rename_proposals(
    root: &std::path::Path,
    file: &str,
    matches: Vec<(usize, usize, bool, String)>,
) {
    let check = |format| {
        run_json(
            root,
            &[
                "--rule",
                "rename.yaml",
                "check",
                "--no-cache",
                "--format",
                format,
                file,
            ],
            0,
        )
    };
    let json = check("json");
    let sarif = check("sarif");
    let hits: Vec<_> = json["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|hit| hit["rule_id"] == "game/rename")
        .collect();
    let results: Vec<_> = sarif["runs"][0]["results"]
        .as_array()
        .expect("results")
        .iter()
        .filter(|hit| hit["ruleId"] == "game/rename")
        .collect();
    assert_eq!(hits.len(), matches.len());
    assert_eq!(results.len(), matches.len());
    for ((hit, result), (start, length, safe, rendered)) in hits.iter().zip(results).zip(matches) {
        assert_eq!(
            result["locations"][0]["physicalLocation"]["region"]["byteOffset"],
            start
        );
        let span = serde_json::json!({"start": start, "end": start + length});
        assert_eq!(hit["location"]["span"], span);
        assert_eq!(hit["fix"]["edits"][0]["span"], span);
        assert_eq!(
            hit["fix"]["safety"],
            if safe { "safe" } else { "unsafe" },
            "{file} at {start}"
        );
        assert_eq!(hit["fix"]["edits"][0]["replacement"], rendered);
        assert_eq!(result.get("fixes").is_some(), safe);
    }
}

#[test]
fn repeated_variadics_must_not_move_inventory_slots() {
    let dir = project();
    let root = dir.path();
    let file = "inventory.js";
    let path = root.join(file);
    for second in ["S", "T"] {
        let yaml = format!(
            "id: game/rename
language: JavaScript
severity: warning
message: Rename
rule:
  pattern: 'pair([$$$S], [$$${second}])'
fix: 'copy([$$$S], [$$${second}])'
lintpile:
  safety: safe
"
        );
        fs::write(root.join("rename.yaml"), yaml).unwrap();
        let mut input = String::from("// café\r\n");
        let mut expected = input.clone();
        let mut matches = Vec::new();
        for (left, right, equivalent) in [
            ("1,,2,3", "1,2,,3", false),
            ("1,,2", "1,2", false),
            ("1,2", "1,,2", false),
            ("1,,2", "1,,2", true),
            ("1,2,", "1,2", true),
        ] {
            let call = format!("pair([{left}], [{right}])");
            let first = if second == "S" { right } else { left };
            let rendered = format!("copy([{first}], [{right}])");
            let safe = equivalent || second == "T";
            matches.push((input.len(), call.len(), safe, rendered.clone()));
            input.push_str(&call);
            expected.push_str(if safe { &rendered } else { &call });
            input.push_str(";\r\n");
            expected.push_str(";\r\n");
        }
        fs::write(&path, &input).unwrap();
        assert_rename_proposals(root, file, matches);
        run(root, &["--rule", "rename.yaml", "fix", "--diff", file], 0);
        assert_eq!(fs::read(&path).unwrap(), input.as_bytes());
        for _ in 0..2 {
            run(root, &["--rule", "rename.yaml", "fix", file], 0);
            assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        }
    }
}
