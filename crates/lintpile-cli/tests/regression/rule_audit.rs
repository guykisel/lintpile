use super::{command, fs, project, rule, run, run_json, Value};

fn closed_reader(root: &std::path::Path, args: &[&str], code: i32) -> String {
    // Close before spawn so even a one-line report hits the broken pipe.
    let (reader, writer) = std::io::pipe().expect("create stdout pipe");
    drop(reader);
    let output = command(root)
        .args(args)
        .stdout(writer)
        .output()
        .expect("run with closed reader");
    assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
    String::from_utf8(output.stderr).expect("UTF-8 stderr")
}

#[test]
fn native_debugger_uses_the_enclosing_binding_only_in_the_first_iterable() {
    // These depend on the native builtins, unlike the standalone YAML fixtures.
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("tests")).unwrap();
    fs::write(
        root.join("tests/build.py"),
        r"from pdb import set_trace as stop
# ok: smells/python-debugger-call
[[stop() for stop in (stop(),)] for stop in (int,)]
# lintpile-exact: smells/python-debugger-call 22..28
[[stop() for stop in (stop(),)] for other in (int,)]
# ruleid: smells/python-debugger-call
# lintpile-exact: smells/python-debugger-call 0..6
stop()
",
    )
    .unwrap();
    run(root, &["test-rules", "tests"], 0);
}

#[test]
fn studio_walkthrough_checks_registration_fixtures_and_enforcement() {
    const ID: &str = "studio/explicit-cook-target";
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let studio = root.join("examples/studio");
    for file in ["lintpile.toml", "studio-rules/cook.yaml", "tests/cook.py"] {
        let dest = studio.join(file);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::copy(repo.join("examples/studio").join(file), dest).unwrap();
    }

    // Compare the published commands as text. Only run reviewed arguments.
    let guide = include_str!("../../../../docs/customizing-lintpile.md");
    let (_, section) = guide.split_once("## Run a private rule").unwrap();
    let (_, block) = section.split_once("```powershell").unwrap();
    let (example, _) = block.split_once("```").unwrap();
    let invoke = |args: &[&str], code| {
        let mut argv = vec!["--config", "examples/studio/lintpile.toml"];
        argv.extend_from_slice(args);
        let line = format!(
            "mise exec -- cargo run --locked -q -p lintpile-cli -- {}",
            argv.join(" ")
        );
        assert!(
            example.lines().any(|s| s == line),
            "missing command: {line}"
        );
        run(root, &argv, code)
    };
    let registration: Value =
        serde_json::from_str(&invoke(&["explain", ID, "--format", "json"], 0)).unwrap();
    assert_eq!(registration["id"], ID);
    assert_eq!(registration["linter"], "yaml");
    assert_eq!(registration["effective_severity"], "error");
    assert_eq!(registration["category"], "correctness");
    assert_eq!(registration["confidence"], "high");

    let summary = invoke(&["test-rules", "tests"], 0);
    assert!(
        summary.starts_with("Rule tests: 1 fixture(s), 3 assertion(s),")
            && summary.ends_with(" 0 failure(s).\n"),
        "{summary}"
    );
    let report: Value =
        serde_json::from_str(&invoke(&["check", "--no-cache", "--format", "json"], 1)).unwrap();
    let hits = report["diagnostics"].as_array().unwrap();
    assert_eq!(hits.len(), 1, "{report}");
    let hit = &hits[0];
    assert_eq!(hit["rule_id"], ID);
    assert!(hit["fix"].is_null());
    let loc = &hit["location"];
    assert_eq!(
        loc["path"].as_str().unwrap().replace('\\', "/"),
        "tests/cook.py"
    );
    assert_eq!(loc["line_col"], serde_json::json!({"line": 3, "column": 5}));
    let source = fs::read_to_string(studio.join("tests/cook.py")).unwrap();
    let span: lintpile_core::Span = serde_json::from_value(loc["span"].clone()).unwrap();
    assert_eq!(&source[span.start..span.end], "cook_assets()");
    let lines: Vec<_> = source.lines().map(str::trim).collect();
    assert!(lines.contains(&"cook_assets(target)"));
    assert!(lines.contains(&r#"description = "cook_assets()""#));
}

#[test]
fn explain_preserves_status_when_the_reader_disconnects() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(
        root.join("rules/demo.yaml"),
        rule("demo", "trace()", "pass"),
    )
    .unwrap();
    for format in ["human", "json"] {
        let args = ["explain", "test/demo", "--format", format];
        let report = run(root, &args, 0);
        assert!(report.contains("test/demo"));
        assert!(report.contains("demo.yaml"));
        assert_eq!(closed_reader(root, &args, 0), "");
        let failure = closed_reader(root, &["explain", "test/absent", "--format", format], 2);
        assert!(failure.contains("unknown rule `test/absent`"), "{failure}");
    }
}

#[test]
fn rule_reports_preserve_status_when_the_reader_disconnects() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let definition = root.join("rules/demo.yaml");
    fs::write(&definition, rule("demo", "trace()", "pass")).unwrap();
    let fixture = root.join("rules/demo.py");
    for format in ["human", "json"] {
        let args = ["rules", "--format", format];
        assert!(run(root, &args, 0).contains("test/demo"));
        assert_eq!(closed_reader(root, &args, 0), "");
    }
    for (call, code) in [("trace()", 0), ("other()", 1)] {
        fs::write(&fixture, format!("# ruleid: test/demo\n{call}\n")).unwrap();
        let summary = run(root, &["test-rules"], code);
        assert!(summary.ends_with(&format!("{code} failure(s).\n")));
        let stderr = closed_reader(root, &["test-rules"], code);
        assert_eq!(stderr.contains("FAIL "), code == 1, "{stderr}");
    }
    fs::write(definition, "not: [valid").unwrap();
    for cmd in ["rules", "test-rules"] {
        assert_ne!(closed_reader(root, &[cmd], 2), "");
    }
}

#[test]
fn rule_audit_preserves_status_when_the_reader_disconnects() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let definition = root.join("rules/demo.yaml");
    fs::write(&definition, rule("demo", "trace()", "pass")).unwrap();
    let fixture = root.join("rules/demo.py");
    let disconnected = |format: &str, code| {
        let stderr = closed_reader(root, &["lint-rules", "--format", format], code);
        assert_eq!(stderr.is_empty(), code != 2, "{stderr}");
    };
    for (id, code) in [("test/demo", 0), ("test/unknown", 1)] {
        fs::write(&fixture, format!("# ruleid: {id}\ntrace()\n")).unwrap();
        let human = run(root, &["lint-rules"], code);
        assert!(human.ends_with(" findings\n"));
        let json = run(root, &["lint-rules", "--format", "json"], code);
        let report: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(report["fixtures"], 1);
        assert_eq!(report["rules"]["test/demo"]["positive"], 1 - code);
        for format in ["human", "json"] {
            disconnected(format, code);
        }
    }
    #[cfg(any(windows, target_os = "linux"))]
    for (args, report) in [
        (&["lint-rules"][..], "rule audit"),
        (&["rules"], "rule list"),
        (&["test-rules"], "rule test summary"),
        (&["explain", "test/demo"], "rule explanation"),
    ] {
        // Unix stdout can silently discard writes to a bad descriptor. Force ENOSPC instead.
        #[cfg(target_os = "linux")]
        let sink = fs::File::options().write(true).open("/dev/full").unwrap();
        #[cfg(windows)]
        let sink = fs::File::open(&fixture).unwrap();
        let output = command(root).args(args).stdout(sink).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr)
            .contains(&format!("failed to write {report} to stdout")));
    }

    fs::write(definition, "not: [valid").unwrap();
    disconnected("human", 2);
}

#[test]
fn rule_commands_reject_orphan_companions_in_their_own_pack() {
    let dir = project();
    let root = dir.path();
    for folder in ["rules", "a/sub", "b/sub"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    fs::write(
        root.join("rules/demo.yaml"),
        rule("demo", "trace()", "pass"),
    )
    .unwrap();
    let quiet = "# ok: test/demo\nother()\n";
    fs::write(root.join("a/sub/game.v2.py"), quiet).unwrap();
    fs::write(root.join("b/game.v2.py"), quiet).unwrap();
    fs::write(
        root.join("b/game.fixed.debug.py"),
        "# ruleid: test/demo\ntrace()\n",
    )
    .unwrap();
    let test = ["test-rules", "a", "b"];
    let audit = ["lint-rules", "a", "b", "--format", "json"];
    assert!(run(root, &test, 0).contains("3 fixture(s)"));
    run(root, &audit, 0);

    for kind in ["fixed", "unchanged"] {
        let name = format!("game.v2.{kind}.py");
        let path = root.join("b/sub").join(&name);
        fs::write(&path, quiet).unwrap();
        let output = command(root).args(test).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        let json = run(root, &audit, 1);
        assert!(json.contains("rule-audit/fixture"));
        for report in [stderr, json] {
            let normalized = report.replace("\\\\", "/").replace('\\', "/");
            assert!(normalized.contains(&format!("sub/{name}")), "{normalized}");
            assert!(normalized.contains("sub/game.v2.py"), "{normalized}");
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), quiet);
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn negative_controls_require_a_nonblank_example_in_both_commands() {
    let dir = project();
    let root = dir.path();
    for folder in ["rules", "cases"] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    fs::write(
        root.join("rules/demo.yaml"),
        rule("demo", "trace()", "pass"),
    )
    .unwrap();
    let path = root.join("cases/demo.py");
    let prefix = "# ruleid: test/demo\ntrace()\n# ok: test/demo\n";
    let audit = ["lint-rules", "cases", "--format", "json"];
    for tail in ["\ntrace()\n", " \t\r\nother()\r\n", "\n", ""] {
        fs::write(&path, format!("{prefix}{tail}")).unwrap();
        let output = command(root)
            .args(["test-rules", "cases"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let failure = String::from_utf8(output.stderr).unwrap();
        assert!(
            failure.contains("demo.py:3: missing target line"),
            "{failure}"
        );
        let report = run_json(root, &audit, 1);
        assert_eq!(report["rules"]["test/demo"]["negative"], 0);
        assert!(report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| { f["code"] == "rule-audit/dangling" && f["line"] == 3 }));
    }
    fs::write(path, format!("{prefix}other()\n")).unwrap();
    run(root, &["test-rules", "cases"], 0);
    assert_eq!(
        run_json(root, &audit, 0)["rules"]["test/demo"]["negative"],
        1
    );
}

#[test]
fn rule_commands_combine_controls_across_pack_roots() {
    let dir = project();
    let root = dir.path();
    for folder in ["rules", "positive", "negative"] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    fs::write(
        root.join("rules/demo.yaml"),
        rule("demo", "trace()", "pass"),
    )
    .unwrap();
    fs::write(
        root.join("positive/demo.py"),
        "# ruleid: test/demo\ntrace()\n",
    )
    .unwrap();
    let quiet = root.join("negative/quiet.py");
    fs::write(&quiet, "# ok: test/demo\nother()\n").unwrap();
    let result = run(
        root,
        &["lint-rules", "positive", "negative", "--format", "json"],
        0,
    );
    let report: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(report["fixtures"], 2);
    assert_eq!(report["rules"]["test/demo"]["positive"], 1);
    assert_eq!(report["rules"]["test/demo"]["negative"], 1);
    run(root, &["test-rules", "positive", "negative"], 0);
    fs::write(&quiet, "# ok: test/demo\ntrace()\n").unwrap();
    run(root, &["test-rules", "positive", "negative"], 1);
    fs::rename(quiet, root.join("negative/demo.py")).unwrap();
    run(root, &["lint-rules", "positive", "negative"], 2);
}

#[test]
fn rule_audit_reports_effective_controls_and_overrides_without_editing_sources() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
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
    let report: Value = serde_json::from_str(&bad).unwrap();
    assert!(report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|finding| finding["code"] == "rule-audit/unknown" && finding["severity"] == "error"));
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
        root.join("lintpile.toml"),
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
    for (example, code) in [
        ("first()\nsecond()", "branch-unasserted"),
        (
            "first()\n# ruleid: test/demo\nfirst(); second()",
            "branch-detail",
        ),
    ] {
        fs::write(&source, format!("# ruleid: test/demo\n{example}\n")).unwrap();
        let audit = run_json(root, &["lint-rules", "--format", "json"], 0);
        let warnings: Vec<_> = audit["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| {
                f["code"]
                    .as_str()
                    .unwrap()
                    .starts_with("rule-audit/branch-")
            })
            .collect();
        assert_eq!(warnings.len(), 1, "{audit}");
        assert_eq!(warnings[0]["code"], format!("rule-audit/{code}"));
        assert_eq!(warnings[0]["rule_id"], "test/demo");
        assert_eq!(warnings[0]["severity"], "warning");
        assert!(warnings[0]["message"].as_str().unwrap().contains("any[2]"));
    }
    fs::write(
        &source,
        "# ruleid: test/demo\nfirst()\n# ruleid: test/demo\nsecond()\n# ok: test/demo\nthird()\n",
    )
    .unwrap();
    let second = run(root, &["lint-rules"], 0);
    assert!(
        !second.contains("rule-audit/branch-") && !second.contains("missing-negative"),
        "{second}"
    );
}

#[test]
fn exclusion_probes_distinguish_assertions_from_changed_matches() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(
        root.join("lintpile.toml"),
        "[linters.yaml]\nuse_builtins = false\n",
    )
    .unwrap();
    let definition = root.join("rules/demo.yaml");
    let yaml = "id: test/demo\nlanguage: Python\nseverity: warning\nmessage: demo\nrule:\n  pattern: trace($X)\n  not:\n    pattern: trace(0)\n";
    fs::write(&definition, yaml).unwrap();
    let fixture = root.join("rules/demo.py");
    let args = ["lint-rules", "--exclusions", "--format", "json"];
    let check = |input: &str, code: &str, detail: &str, line: Value| {
        fs::write(&fixture, input).unwrap();
        let report = run_json(root, &args, 0);
        let findings: Vec<_> = report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| {
                f["code"]
                    .as_str()
                    .unwrap()
                    .starts_with("rule-audit/exclusion-")
            })
            .collect();
        assert_eq!(findings.len(), 1, "{report}");
        let finding = findings[0];
        assert_eq!(
            finding["code"],
            format!("rule-audit/exclusion-{code}"),
            "{report}"
        );
        assert_eq!(finding["line"], line);
        assert!(
            finding["message"].as_str().unwrap().contains(detail),
            "{finding}"
        );
    };
    check(
        "# ruleid: test/demo\ntrace(1)\n",
        "witness",
        "rule.not",
        Value::Null,
    );
    assert!(!run(root, &["lint-rules", "--format", "json"], 0).contains("exclusion-"));
    check(
        "# ruleid: test/demo\ntrace(1); trace(0)\n",
        "unasserted",
        "1 to 2",
        2.into(),
    );
    check(
        "# lintpile-exact: test/demo 0..8\ntrace(1); trace(0)\n",
        "protected",
        "lintpile-exact",
        2.into(),
    );
    check(
        "# ruleid: test/demo\ntrace(1); trace(0)\n# ok: test/demo\ntrace(0)\n",
        "protected",
        "by ok",
        4.into(),
    );
    fs::write(
        &definition,
        yaml.replace("    pattern: trace(0)", "    not:\n      pattern: trace(1)"),
    )
    .unwrap();
    fs::write(&fixture, "# ruleid: test/demo\ntrace(1)\n").unwrap();
    let output = run(root, &args, 0);
    assert!(output.contains("exclusion-invalid"), "{output}");
    fs::write(&fixture, "# ruleid: test/demo\ntrace(0)\n").unwrap();
    assert!(!run(root, &args, 1).contains("exclusion-"));
}

#[test]
fn exclusion_protection_maps_each_deletion_to_all_failing_controls() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(
        root.join("lintpile.toml"),
        "[linters.yaml]\nuse_builtins = false\n",
    )
    .unwrap();
    fs::write(
        root.join("rules/demo.yaml"),
        "id: test/demo
language: Python
severity: warning
message: demo
rule:
  pattern: trace($X)
  not:
    any:
      - pattern: trace(0)
      - pattern: trace(1)
",
    )
    .unwrap();
    fs::write(
        root.join("rules/a.py"),
        "# ok: test/demo\ntrace(0)\n# ok: test/demo\ntrace(1)\ntrace(0)\n",
    )
    .unwrap();
    fs::write(
        root.join("rules/b.py"),
        "# ok: test/demo\ntrace(0)\n# lintpile-exact: test/demo 0..8\ntrace(2)\ntrace(0)\n",
    )
    .unwrap();
    let output = run(root, &["lint-rules", "--exclusions", "--format", "json"], 0);
    let audit: Value = serde_json::from_str(&output).unwrap();
    let mut rows = std::collections::BTreeMap::new();
    for f in audit["findings"].as_array().unwrap() {
        if f["code"] == "rule-audit/exclusion-protected" {
            let evidence = &f["protection"];
            let predicate = evidence["predicate"].as_str().expect("mutation identity");
            assert!(rows.insert(predicate, &evidence["assertions"]).is_none());
        }
    }
    let zero = serde_json::json!({"fixture":"a.py", "kind":"ok", "line":2});
    let one = serde_json::json!({"fixture":"a.py", "kind":"ok", "line":4});
    let other = serde_json::json!({"fixture":"b.py", "kind":"ok", "line":2});
    let exact = serde_json::json!({"fixture":"b.py", "kind":"lintpile-exact"});
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows["rule.not"],
        &serde_json::json!([zero, one, exact, other])
    );
    assert_eq!(
        rows["rule.not.any[1]"],
        &serde_json::json!([zero, exact, other])
    );
    assert_eq!(rows["rule.not.any[2]"], &serde_json::json!([one]));
}

#[test]
fn exclusion_probes_bound_effective_rules_and_respect_eligibility() {
    let dir = project();
    let root = dir.path();
    for pack in ["base", "rules"] {
        fs::create_dir(root.join(pack)).unwrap();
    }
    fs::write(
        root.join("lintpile.toml"),
        "[linters.yaml]\nuse_builtins = false\nrule_dirs = ['base','rules']\n",
    )
    .unwrap();
    fs::write(root.join("base/demo.yaml"), rule("demo", "other()", "pass")).unwrap();
    let mut yaml = String::from("id: test/demo\nlanguage: Python\nseverity: warning\nmessage: demo\nfiles: ['demo.py']\nrule:\n  pattern: trace($X)\n  not:\n    any:\n");
    for n in 0..16 {
        use std::fmt::Write;
        writeln!(yaml, "      - pattern: trace({n})").unwrap();
    }
    fs::write(root.join("rules/demo.yaml"), yaml).unwrap();
    fs::write(root.join("rules/other.py"), "# ok: test/demo\ntrace(1)\n").unwrap();
    let args = ["lint-rules", "--exclusions", "--format", "json"];
    let inactive = run(root, &args, 0);
    assert!(
        inactive.contains("rule-audit/inactive") && !inactive.contains("exclusion-"),
        "{inactive}"
    );
    fs::write(root.join("rules/demo.py"), "# ok: test/demo\ntrace(0)\n").unwrap();
    let output = run(root, &args, 0);
    assert!(output.contains("rule-audit/override"), "{output}");
    assert_eq!(output.matches("exclusion-protected").count(), 2, "{output}");
    assert_eq!(output.matches("exclusion-witness").count(), 14);
    assert_eq!(output.matches("exclusion-budget").count(), 1);
}

#[test]
fn exclusion_probes_detect_a_lost_hit_under_nested_negation() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(
        root.join("rules/demo.yaml"),
        "id: test/demo
language: Python
severity: warning
message: demo
rule:
  pattern: trace($X)
  not:
    not:
      any:
        - pattern: trace(1)
        - pattern: trace(2)
",
    )
    .unwrap();
    fs::write(
        root.join("rules/demo.py"),
        "# ruleid: test/demo\ntrace(1)\n",
    )
    .unwrap();
    let report = run_json(root, &["lint-rules", "--exclusions", "--format", "json"], 0);
    assert!(
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["code"] == "rule-audit/exclusion-protected"
                && f["line"] == 2
                && f["protection"]["assertions"]
                    == serde_json::json!([{"fixture":"demo.py", "kind":"ruleid", "line":2}])
                && f["message"].as_str().unwrap().contains(
                    "rule.not.not.any[1] changes matches (1 to 0). Protected by ruleid."
                )),
        "{report}"
    );
}

#[test]
fn exact_spans_check_the_whole_fixture_for_selected_rules_only() {
    let dir = project();
    let root = dir.path();
    for folder in ["rules", "tests"] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    fs::write(
        root.join("rules/demo.yaml"),
        rule("demo", "trace()", "pass"),
    )
    .unwrap();
    fs::write(
        root.join("rules/other.yaml"),
        rule("other", "other()", "pass"),
    )
    .unwrap();
    let fixture = root.join("tests/demo.py");
    let args = ["test-rules", "tests"];
    let input="# lintpile-exact: test/demo 0..7 9..16\r\n# ok: test/other\r\ntrace(); trace()\r\nother()\r\n";
    fs::write(&fixture, input).unwrap();
    run(root, &args, 0);
    for bad in [
        input.replace("trace(); trace()", "trace(); quiet()"),
        input.replace("9..16", "0..7"),
        input.replace("9..16", "9..15"),
        input.replace("9..16", "bad"),
        input.replace("test/demo", "test/missing"),
        format!("{input}trace()\n"),
    ] {
        fs::write(&fixture, bad).unwrap();
        run(root, &args, 1);
    }
    fs::write(&fixture, "# ruleid: test/demo\ntrace(); trace()\ntrace()\n").unwrap();
    run(root, &args, 0);
}

#[test]
fn fixture_signature_preserves_first_assertion_and_raw_spans() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("tests")).unwrap();
    let path = root.join("tests/game.py");
    let check = |text: &str, code, count| {
        fs::write(&path, text).unwrap();
        let summary = run(root, &["test-rules", "tests"], code);
        assert!(
            summary.contains(&format!("{count} assertion(s)")),
            "{summary}"
        );
        let audit = run(root, &["lint-rules", "tests", "--format", "json"], code);
        assert_eq!(audit.contains("rule-audit/fixture"), code == 1, "{audit}");
        assert_eq!(fs::read(&path).unwrap(), text.as_bytes());
    };
    for (first, target, code) in [
        ("ok", "breakpoint()", 1),
        ("ok", "pass", 0),
        ("ruleid", "pass", 1),
    ] {
        let fixture = format!(
            "\u{feff}# {first}: smells/python-breakpoint\r\n{target}\r\n\
             # ruleid: smells/python-breakpoint\r\nbreakpoint()\r\n"
        );
        check(&fixture, code, 2);
    }
    let exact = "\u{feff}# lintpile-exact: smells/python-breakpoint 0..12\r\nbreakpoint()\r\n";
    fs::write(root.join("tests/game.unchanged.py"), exact).unwrap();
    check(exact, 0, 1);
}

#[test]
fn exact_branch_credit_needs_a_changed_span_for_this_fixture_and_rule() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let definition = root.join("rules/menu.yaml");
    let header = "id: test/menu\nlanguage: Python\nseverity: warning\nmessage: menu\nrule:\n";
    let arms = ["    - pattern: trace(1)\n", "    - pattern: trace(2)\n"];
    let install = |options: &[&str]| {
        fs::write(&definition, format!("{header}  any:\n{}", options.concat())).unwrap();
    };
    let source = root.join("rules/menu.py");
    let audit = |exit| {
        run_json(
            root,
            &["lint-rules", "--no-builtin-rules", "--format", "json"],
            exit,
        )
    };
    let test = |exit| {
        run_json(
            root,
            &["test-rules", "--no-builtin-rules", "--format", "json"],
            exit,
        )
    };
    let details = |audit: &Value| {
        audit["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["code"] == "rule-audit/branch-detail")
            .map(|f| f["message"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    for (marker, warnings) in [
        ("ruleid: test/menu", 2),
        ("lintpile-exact: test/menu 0..8 10..18", 0),
    ] {
        fs::write(
            &source,
            format!("# {marker}\ntrace(1); trace(2)\n# ok: test/menu\ntrace(3)\n"),
        )
        .unwrap();
        install(&arms);
        let report = test(0);
        assert_eq!(report["schema"], "lintpile.rule-tests.v1");
        let fixture = &report["fixtures"][0];
        assert_eq!(fixture["fixture"], "menu.py");
        assert_eq!(fixture["observed"]["lines"]["2"]["test/menu"], "match");
        assert_eq!(
            fixture["verified_exact"].as_array().unwrap().len(),
            usize::from(warnings == 0)
        );
        let offset = marker.len() + 3;
        assert_eq!(
            fixture["observed"]["spans"]["test/menu"]["2"],
            serde_json::json!([[offset, offset + 8], [offset + 10, offset + 18]])
        );
        assert_eq!(details(&audit(0)).len(), warnings);
        for arm in arms {
            install(&[arm]);
            test(i32::from(warnings == 0));
        }
    }
    install(&arms);
    // One exact assertion cannot protect a different fixture or ID.
    fs::write(
        root.join("rules/alias.yaml"),
        header.replace("test/menu", "test/alias") + "  pattern: trace(1)\n",
    )
    .unwrap();
    fs::write(
        &source,
        "# ruleid: test/menu\n# lintpile-exact: test/alias 0..8\ntrace(1); trace(2)\n",
    )
    .unwrap();
    assert_eq!(details(&audit(0)).len(), 2);
    fs::write(
        root.join("rules/other.py"),
        "# lintpile-exact: test/menu 0..8\ntrace(1)\n",
    )
    .unwrap();
    let warnings = details(&audit(0));
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("any[2]"));
    fs::write(
        root.join("rules/other.py"),
        "# lintpile-exact: test/menu 0..7\ntrace(1); trace(2)\n",
    )
    .unwrap();
    assert_eq!(details(&audit(1)).len(), 2);
}

#[test]
fn structured_fixture_mismatches_distinguish_hits_from_setup_failures() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(
        root.join("rules/demo.yaml"),
        rule("demo", "trace()", "pass"),
    )
    .unwrap();
    let input = "# ruleid: test/demo\nother()\n# ok: test/demo\ntrace()\n# ok: test/unknown\ntrace()\n# ok: test/demo\n";
    fs::write(root.join("rules/game.py"), input).unwrap();
    for cmd in ["test-rules", "lint-rules"] {
        let report = run_json(root, &[cmd, "--format", "json"], 1);
        let rows = &report[if cmd == "test-rules" {
            "failures"
        } else {
            "findings"
        }];
        let errors: Vec<_> = rows
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| cmd == "test-rules" || f["code"] == "rule-audit/fixture")
            .collect();
        assert_eq!(errors.len(), 4);
        assert_eq!(
            errors[0]["mismatch"],
            serde_json::json!({"kind":"missing-hit","rule_id":"test/demo","found":[]})
        );
        assert_eq!(
            errors[1]["mismatch"],
            serde_json::json!({"kind":"unexpected-hit","rule_id":"test/demo"})
        );
        assert_eq!(errors[1]["fixture"], "game.py");
        assert_eq!(errors[1]["line"], 4);
        assert!(errors[2..].iter().all(|f| f.get("mismatch").is_none()));
        assert_eq!(closed_reader(root, &[cmd, "--format", "json"], 1), "");
    }
}

#[test]
fn stacked_control_errors_follow_the_directive_not_its_example() {
    let dir = project();
    let root = dir.path();
    for folder in ["rules", "cases"] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    fs::write(
        root.join("rules/demo.yaml"),
        rule("demo", "trace()", "pass"),
    )
    .unwrap();
    fs::write(
        root.join("rules/other.yaml"),
        rule("other", "other()", "pass").replace("Python", "JavaScript"),
    )
    .unwrap();
    let audit = ["lint-rules", "cases", "--format", "json"];
    let path = root.join("cases/menu.py");
    for (stack, typo, inactive) in [
        (
            "# ok: test/typo\n# ok: test/other\n# ruleid: test/demo",
            1,
            2,
        ),
        (
            "# ok: test/other\n# ruleid: test/demo\n# ok: test/typo",
            3,
            1,
        ),
        (
            "# ruleid: test/typo\n# ok: test/other\n# lintpile-exact: test/demo 0..7",
            1,
            2,
        ),
    ] {
        fs::write(&path, format!("{stack}\ntrace()\n")).unwrap();
        let suite = run_json(root, &["test-rules", "cases", "--format", "json"], 1);
        assert_eq!(suite["failures"][0]["line"], typo);
        assert!(suite["failures"][0].get("mismatch").is_none());
        assert_eq!(suite["fixtures"][0]["expected"]["ok"]["4"][0], "test/other");
        let report = run_json(root, &audit, 1);
        assert_eq!(report["rules"]["test/demo"]["positive"], 1);
        let findings = report["findings"].as_array().unwrap();
        for (code, line) in [("unknown", typo), ("fixture", typo), ("inactive", inactive)] {
            let finding = findings
                .iter()
                .find(|f| f["code"] == format!("rule-audit/{code}"))
                .unwrap();
            assert_eq!(finding["line"], line, "{finding}");
        }
    }
    fs::write(
        &path,
        "# ok: test/demo\n# ok: test/demo\n# ok: test/other\n",
    )
    .unwrap();
    let report = run_json(root, &audit, 1);
    let mut lines: Vec<_> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["code"] == "rule-audit/dangling")
        .map(|f| f["line"].as_u64().unwrap())
        .collect();
    lines.sort_unstable();
    assert_eq!(lines, [1, 3]);
    for example in ["trace()", "quiet()"] {
        fs::write(
            &path,
            format!("# ok: test/demo\n# ruleid: test/demo\n{example}\n"),
        )
        .unwrap();
        let report = run_json(root, &audit, 1);
        let mismatch = report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["code"] == "rule-audit/fixture")
            .unwrap();
        assert_eq!(mismatch["line"], 3);
        assert_eq!(mismatch["mismatch"]["rule_id"], "test/demo");
    }
}
