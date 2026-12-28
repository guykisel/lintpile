use super::{command, fs, init_git, project, rule, run, Path, Value};

fn rejected(root: &Path, args: &[&str], reason: &str) {
    let out = command(root).args(args).output().expect("run lintpile");
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let error = String::from_utf8(out.stderr).expect("UTF-8 error");
    assert!(error.contains(reason), "{error}");
}

#[test]
fn required_pack_is_checked_before_cache_and_staged_checks_use_index_policy() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    fs::write(root.join("lintpile.toml"), "[workspace]\ncache_dir='.cache'\n[policy]\nfail_on_categories=[]\n[linters.yaml]\nuse_builtins=false\nrule_dirs=['optional','studio']\nrequired_rule_dirs=['studio']\n").unwrap();
    fs::write(root.join("case.py"), "trace()\n").unwrap();
    let pack = root.join("studio");
    fs::create_dir(&pack).unwrap();
    let file = pack.join("test.yaml");
    fs::write(&file, rule("demo", "trace()", "pass")).unwrap();
    git(&["add", "lintpile.toml", "case.py", "studio"]);
    let check = ["check", "case.py"];
    for _ in 0..2 {
        assert!(run(root, &check, 1).contains("test/demo"));
    }
    fs::remove_file(&file).unwrap();
    rejected(root, &check, "contains no rules");
    fs::remove_dir(&pack).unwrap();
    rejected(root, &check, "required YAML rule directory");
    rejected(root, &["check", "--no-cache", "--shadow"], "studio");
    let baseline = root.join("approved.json");
    fs::write(&baseline, "original").unwrap();
    rejected(
        root,
        &["check", "--write-baseline", "approved.json"],
        "studio",
    );
    assert_eq!(fs::read(&baseline).unwrap(), b"original");
    assert!(run(root, &["check", "--staged"], 1).contains("test/demo"));
    git(&["rm", "--cached", "studio/test.yaml"]);
    fs::create_dir(&pack).unwrap();
    fs::write(&file, rule("demo", "trace()", "pass")).unwrap();
    rejected(root, &["check", "--staged"], "studio");
}

#[test]
fn override_policy_explains_the_winner_and_rechecks_changed_layers() {
    let dir = project();
    let root = dir.path();
    let configure = |extra: &str| {
        fs::write(root.join("lintpile.toml"), format!("[workspace]\ncache_dir='.cache'\n[policy]\nfail_on_categories=[]\n[linters.yaml]\nuse_builtins=false\nrule_dirs=['base','team']\n{extra}\n")).unwrap();
    };
    for name in ["base", "team"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    let base = rule("demo", "old()", "pass");
    let overlay = root.join("team/new.yaml");
    fs::write(root.join("base/base.yaml"), &base).unwrap();
    fs::write(&overlay, rule("demo", "trace()", "pass")).unwrap();
    fs::write(root.join("case.py"), "trace()\n").unwrap();
    configure("");
    run(root, &["check", "case.py"], 1);
    configure("allowed_overrides=[]");
    rejected(root, &["check", "case.py"], "test/demo");
    configure("allowed_overrides=['test/demo']");
    let explain = run(root, &["explain", "test/demo", "--format", "json"], 0);
    let policy: Value = serde_json::from_str(&explain).unwrap();
    assert_eq!(
        policy["origins"],
        serde_json::json!(["base/base.yaml", "team/new.yaml"])
    );
    assert_eq!(policy["effective_severity"], "error");
    assert!(run(root, &["explain", "test/demo"], 0).contains("team/new.yaml"));
    for (pattern, code) in [("trace()", 1), ("other()", 0)] {
        fs::write(&overlay, rule("demo", pattern, "pass")).unwrap();
        for extra in [vec![], vec![], vec!["--no-cache"]] {
            let mut args = vec!["check", "case.py"];
            args.extend(extra);
            run(root, &args, code);
        }
    }
    configure("allowed_overrides=['test/demo']\n[rules]\n'test/demo'='off'");
    let disabled = run(root, &["explain", "test/demo", "--format", "json"], 0);
    assert_eq!(
        serde_json::from_str::<Value>(&disabled).unwrap()["effective_severity"],
        "off"
    );
    fs::write(root.join("team/duplicate.yaml"), base).unwrap();
    rejected(root, &["check", "case.py"], "duplicate rule ID");
}

#[test]
fn disabled_yaml_skips_optional_files_but_rejects_explicit_requests() {
    let dir = project();
    let root = dir.path();
    let config = root.join("lintpile.toml");
    let disabled = "[linters.yaml]\nenabled=false\nrule_dirs=['studio']\n";
    fs::write(&config, disabled).unwrap();
    fs::create_dir(root.join("studio")).unwrap();
    let file = root.join("studio/test.yaml");
    fs::write(&file, "id: [").unwrap();
    fs::write(root.join("case.py"), "trace()\n").unwrap();
    run(root, &["check", "case.py"], 0);
    rejected(
        root,
        &["rules", "--rule-dir", "studio"],
        "YAML linter enabled",
    );
    rejected(
        root,
        &["rules", "--no-builtin-rules"],
        "YAML linter enabled",
    );
    for (dirs, expected) in [("", 0), ("studio", 2)] {
        let out = command(root)
            .env("LINTPILE_RULE_DIRS", dirs)
            .arg("rules")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected), "{dirs:?} {out:?}");
        if expected == 2 {
            assert!(String::from_utf8_lossy(&out.stderr).contains("YAML linter enabled"));
        }
    }
    fs::write(
        &config,
        format!("{disabled}required_rule_dirs=['studio']\n"),
    )
    .unwrap();
    rejected(root, &["rules"], "YAML linter enabled");
    fs::write(&file, rule("demo", "trace()", "pass")).unwrap();
    let policy = format!("{disabled}[rules]\n 'test/demo'='warning'\n");
    fs::write(&config, &policy).unwrap();
    rejected(root, &["rules", "--strict-rule-ids"], "test/demo");
    fs::write(&config, policy.replace("false", "true")).unwrap();
    assert!(run(root, &["rules", "--strict-rule-ids"], 0).contains("test/demo"));
}

#[cfg(feature = "arch")]
#[test]
fn repository_guards_rule_pack_inputs() {
    let dir = project();
    let root = dir.path();
    let policy = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../lintpile.toml");
    fs::copy(policy, root.join("lintpile.toml")).unwrap();
    let src = root.join("crates/lintpile-smells/src");
    fs::create_dir_all(src.join("nested")).unwrap();
    for path in ["lib.rs", "nested/check.rs", "rule_sources.rs"] {
        fs::write(
            src.join(path),
            "fn load() { let _ = std::fs::read(\"sample\"); }\n",
        )
        .unwrap();
    }
    fs::write(src.join("nested/quiet.rs"), "// std::fs::read is not a snapshot read\nfn load(ctx: &WorkspaceContext) { let _ = ctx.fs.read_bytes(path); }\n").unwrap();
    for (pack, source) in [
        ("files", "fn load() { let _ = std::env::var(\"MODE\"); }"),
        ("unreal", "use std::process::Command;"),
        ("arch", "use std::env::var_os;"),
        ("cli", "use std::process::Command;"),
    ] {
        let dir = root.join(format!("crates/lintpile-{pack}/src"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("lib.rs"), format!("{source}\n")).unwrap();
    }
    fs::write(
        src.join("main.rs"),
        "// std::env::var\nuse std::process::ExitCode;\nuse std::env::consts::OS;\n",
    )
    .unwrap();
    fs::write(src.join("all.rs"), "use std::env::vars;\n").unwrap();
    fs::write(src.join("native.rs"), "use std::env::vars_os;\n").unwrap();
    // The same repository policy guards workspace dependency edges.
    fs::write(
        root.join("crates/lintpile-files/Cargo.toml"),
        "[package]\nname='lintpile-files'\nversion='0.1.0'\n[dependencies]\nlintpile-arch='1'\n",
    )
    .unwrap();
    fs::write(
        root.join("crates/lintpile-arch/Cargo.toml"),
        "[package]\nname='lintpile-arch'\nversion='0.1.0'\n",
    )
    .unwrap();
    let rules = super::registration::catalog(root);
    let report: Value = serde_json::from_str(&run(
        root,
        &["check", "--shadow", "--no-cache", "--format", "json"],
        0,
    ))
    .unwrap();
    let paths = |id: &str| {
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["rule_id"] == id)
            .map(|d| {
                let rule = super::registration::registration(&rules, d);
                assert_eq!(rule["fixable"], false);
                d["location"]["path"].as_str().unwrap().replace('\\', "/")
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        paths("arch/forbidden-dependency"),
        ["crates/lintpile-files/Cargo.toml"]
    );
    assert_eq!(
        paths("arch/forbidden-import"),
        [
            "crates/lintpile-arch/src/lib.rs",
            "crates/lintpile-files/src/lib.rs",
            "crates/lintpile-smells/src/all.rs",
            "crates/lintpile-smells/src/lib.rs",
            "crates/lintpile-smells/src/native.rs",
            "crates/lintpile-smells/src/nested/check.rs",
            "crates/lintpile-smells/src/rule_sources.rs",
            "crates/lintpile-unreal/src/lib.rs"
        ]
    );
}

// Run one sample through real discovery and compare rule locations, not totals.
// Keep expected owners independent of the selectors under test.
type RouteCase<'a> = (&'a str, &'a [(&'a str, u64)]);

fn assert_rule_routes(root: &Path, sample: &str, cases: &[RouteCase<'_>]) {
    let mut args = vec![
        "check",
        "--no-cache",
        "--require-source",
        "--format",
        "agent",
    ];
    for &(path, _) in cases {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, sample).unwrap();
        args.push(path);
    }
    let out = run(root, &args, 1);
    let report: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["summary"]["files_scanned"], cases.len(), "{out}");
    let mut expected = Vec::new();
    for &(path, hits) in cases {
        for &(rule, line) in hits {
            expected.push((path.to_owned(), rule, line));
        }
    }
    let mut actual = Vec::new();
    for finding in report["findings"].as_array().unwrap() {
        let rule = finding["rule_id"].as_str().unwrap();
        if expected.iter().any(|(_, id, _)| *id == rule) {
            let path = finding["file"].as_str().unwrap().replace('\\', "/");
            actual.push((path, rule, finding["line"].as_u64().unwrap()));
        }
    }
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

#[cfg(feature = "arch")]
#[test]
fn repository_policies_follow_the_intended_source_paths() {
    let dir = project();
    let root = dir.path();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::copy(repo.join("lintpile.toml"), root.join("lintpile.toml")).unwrap();
    let rules = "crates/lintpile-cli/rules/project";
    fs::create_dir_all(root.join(rules)).unwrap();
    for name in ["physical-line.yaml", "expression-split.yaml"] {
        fs::copy(repo.join(rules).join(name), root.join(rules).join(name)).unwrap();
    }

    // A fixture basename would match the test-only globs even if a production
    // selector disappeared. Exercise both direct and nested source files.
    let sample = r#"fn scan(text: &str, expr: Node) {
    // std::fs::read("comment")
    let _ = std::fs::read("sample");
    for line in text.lines() { inspect(line); }
    let _ = expr.text().split_once("==");
}
"#;
    let host = ("arch/forbidden-import", 3);
    let syntax = [
        host,
        ("project/expression-text-split", 5),
        ("project/physical-line-syntax", 4),
    ];
    assert_rule_routes(
        root,
        sample,
        &[
            ("crates/lintpile-arch/src/lib.rs", &syntax),
            ("crates/lintpile-smells/src/nested/scan.rs", &syntax),
            ("crates/lintpile-unreal/src/nested/scan.rs", &syntax),
            ("crates/lintpile-files/src/nested/scan.rs", &[host]),
            ("crates/unreal-ini/src/lib.rs", &[host]),
            ("crates/lintpile-engine/src/lib.rs", &[]),
        ],
    );
}

#[test]
fn unreal_namespace_policy_distinguishes_headers_from_implementation_files() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("lintpile.toml"), "[targets]\nunreal='5.4'\n").unwrap();
    let header = [("unreal/cpp-using-namespace-header", 1)];
    assert_rule_routes(
        root,
        "using namespace Game;\nvoid Local(){ using namespace Game; }\n",
        &[
            ("Source/Game/Api.h", &header),
            ("Source/Game/Api.hh", &header),
            ("Source/Game/Api.hpp", &header),
            // Add .hxx when language detection supports it (#1009).
            ("Source/Game/Api.cpp", &[]),
        ],
    );
}

#[test]
fn mixed_case_yaml_sources_preserve_layer_order_and_staged_bytes() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    fs::write(root.join("lintpile.toml"), "[policy]\nfail_on_categories=[]\n[linters.yaml]\nuse_builtins=false\nrule_dirs=['z','a.YmL']\n").unwrap();
    fs::create_dir_all(root.join("z/nested")).unwrap();
    fs::write(
        root.join("z/nested/base.YaML"),
        rule("demo", "old()", "pass"),
    )
    .unwrap();
    fs::write(root.join("z/ignore.yaml.inc"), "id: [").unwrap();
    fs::write(root.join("case.py"), "trace()\n").unwrap();
    let file = root.join("a.YmL");
    fs::write(&file, rule("demo", "trace()", "pass")).unwrap();
    let explain: Value =
        serde_json::from_str(&run(root, &["explain", "test/demo", "--format", "json"], 0)).unwrap();
    assert_eq!(
        explain["origins"],
        serde_json::json!(["z/nested/base.YaML", "a.YmL"])
    );
    run(root, &["check", "--rule", "a.YmL", "case.py"], 1);
    rejected(
        root,
        &["rules", "--rule", "z/ignore.yaml.inc"],
        "expected an existing",
    );
    git(&["add", "lintpile.toml", "case.py", "z", "a.YmL"]);
    fs::write(file, rule("demo", "other()", "pass")).unwrap();
    run(root, &["check", "case.py"], 0);
    assert!(run(root, &["check", "--staged"], 1).contains("test/demo"));
}

#[test]
fn human_check_explains_advisory_errors_without_changing_enforcement() {
    let dir = project();
    let root = dir.path();
    let config = root.join("lintpile.toml");
    let script = root.join("probe.py");
    fs::write(&script, "def debug():\n    breakpoint()\n").unwrap();
    fs::write(&config, "").unwrap();

    let check = |args: &[&str], exit, enforcement: &str| {
        let mut cmd = vec!["check", "--no-cache", "probe.py"];
        cmd.extend_from_slice(args);
        let human = run(root, &cmd, exit);
        cmd.extend(["--format", "agent"]);
        let report: Value = serde_json::from_str(&run(root, &cmd, exit)).unwrap();
        assert_eq!(report["summary"]["enforcement"], enforcement);
        human
    };
    let help = run(root, &["check", "--help"], 0);
    assert!(help.contains("Category, confidence and shadow policy still apply"));
    let category = "Advisory errors: 1 (category 'smell' excluded)";
    for args in [&[][..], &["--fail-on", "error"][..]] {
        let human = check(args, 0, "pass");
        assert!(human.contains(category), "{human}");
    }
    let shadow = check(&["--shadow"], 0, "shadow");
    assert!(shadow.contains("Advisory errors: 1 (shadow mode)"));
    assert!(!shadow.contains("excluded"));

    fs::write(&config, "[policy]\nfail_on_categories = []\n").unwrap();
    let blocked = check(&["--fail-on", "error"], 1, "block");
    assert!(blocked.contains("smells/python-breakpoint"));
    assert!(!blocked.contains("Advisory errors"));
    assert!(check(&["--shadow"], 0, "shadow").contains("shadow mode"));

    fs::write(&script, "import pdb\nbreakpoint()\npdb.set_trace()\n").unwrap();
    fs::write(
        &config,
        "[policy]\nfail_on_categories = []\n[rules]\n'smells/python-debugger-call' = 'error'\n",
    )
    .unwrap();
    let mixed = check(&[], 1, "block");
    assert!(mixed.contains("2 error(s)"), "{mixed}");
    assert!(
        mixed.contains("Advisory errors: 1 (confidence below high)"),
        "{mixed}"
    );
    let output = root.join("report.txt");
    assert_eq!(
        run(root, &["check", "--output", "report.txt", "probe.py"], 1),
        ""
    );
    assert!(fs::read_to_string(output)
        .unwrap()
        .contains("confidence below high"));

    fs::write(
        &config,
        "[policy]\nshadow = true\n[rules]\n'smells/python-debugger-call' = 'error'\n",
    )
    .unwrap();
    let shadow = check(&[], 0, "shadow");
    assert!(
        shadow.contains("Advisory errors: 2 (shadow mode)"),
        "{shadow}"
    );

    fs::write(&script, "import pdb\npdb.set_trace()\n").unwrap();
    fs::write(&config, "").unwrap();
    let warning = check(&["--fail-on", "warning"], 0, "pass");
    assert!(warning.contains("1 warning(s)"), "{warning}");
    assert!(!warning.contains("Advisory errors"), "{warning}");

    fs::write(
        &config,
        "[policy]\nfail_on_categories = []\nmin_fail_confidence = 'medium'\n",
    )
    .unwrap();
    assert!(!check(&[], 0, "pass").contains("Advisory errors"));
    assert!(!check(&["--fail-on", "warning"], 1, "block").contains("Advisory errors"));
}

#[test]
fn clean_jsx_label_passes_the_whole_policy_with_both_rules_active() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\n[policy]\nfail_on_categories=[]\nmin_fail_confidence='high'\n\
         [rules]\n'smells/js-empty-catch'='error'\n",
    )
    .unwrap();
    let check = |source: &str, exit, id: &str, severity: &str, span: std::ops::Range<usize>| {
        fs::write(root.join("hud.jsx"), source).unwrap();
        let args = [
            "check",
            "--no-cache",
            "--fail-on",
            "error",
            "--format",
            "json",
            "hud.jsx",
        ];
        let report: Value = serde_json::from_str(&run(root, &args, exit)).unwrap();
        assert_eq!(report["metrics"]["files_scanned"], 1);
        assert!(
            report["diagnostics"].as_array().unwrap().iter().any(|d| {
                d["rule_id"] == id
                    && d["severity"] == severity
                    && d["location"]["span"] == serde_json::json!(span)
            }),
            "{report}"
        );
    };

    // A quiet example is inconclusive if either rule is ineligible for this path.
    check("debugger;\n", 1, "smells/js-debugger", "error", 0..9);
    check(
        "try { load(); } catch (e) {}\n",
        1,
        "smells/js-empty-catch",
        "error",
        16..28,
    );
    // Any blocking rule must fail the check. The unrelated hint should remain visible.
    check(
        "const hud = <Text>debugger;</Text>;\nconsole.log(hud);\n",
        0,
        "smells/js-console-log",
        "hint",
        36..52,
    );
}

#[test]
fn declared_defold_scripts_share_lua_rules_without_changing_paths() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(
        root.join("rules/menu.yaml"),
        r#"id: studio/menu
language: Lua
severity: warning
message: Review input focus
files: ["**/*.gui_script"]
rule:
  pattern: acquire_focus()
"#,
    )
    .unwrap();
    let config = root.join("lintpile.toml");
    let scripts = ["hero.script", "menu.gui_script", "world.render_script"];
    for path in scripts {
        fs::write(
            root.join(path),
            r#"error("TODO")
acquire_focus()
error("TODO") -- lintpile-ignore[smells/lua-todo-error]
local note = "-- lintpile-ignore-file[*]"
"#,
        )
        .unwrap();
    }
    fs::write(root.join("other.script.txt"), "error(\"TODO\")\n").unwrap();
    let check = |extra: &[&str]| {
        let mut args = vec!["check", "--shadow", "--format", "json"];
        args.extend_from_slice(extra);
        let report: Value = serde_json::from_str(&run(root, &args, 0)).unwrap();
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["linter"] == "yaml")
            .cloned()
            .collect::<Vec<_>>()
    };
    fs::write(&config, "[targets]\nlua='5.1'\n").unwrap();
    assert_eq!(check(&[]), Vec::<Value>::new());
    fs::write(&config, "[targets]\nDefold='1'\n").unwrap();
    let hits = check(&[]);
    assert_eq!(hits.len(), 4, "{hits:?}");
    for (d, (path, rule, start, end)) in hits.iter().zip([
        (scripts[0], "smells/lua-todo-error", 0, 13),
        (scripts[1], "smells/lua-todo-error", 0, 13),
        (scripts[1], "studio/menu", 14, 29),
        (scripts[2], "smells/lua-todo-error", 0, 13),
    ]) {
        assert_eq!(d["rule_id"], rule);
        assert_eq!(d["location"]["path"], path);
        assert_eq!(d["location"]["span"]["start"], start);
        assert_eq!(d["location"]["span"]["end"], end);
        assert!(d["fix"].is_null());
    }
    assert_eq!(check(&[]), hits);
    assert_eq!(check(&["--no-cache"]), hits);
    git(&[
        "add",
        "lintpile.toml",
        "rules",
        "hero.script",
        "menu.gui_script",
        "world.render_script",
    ]);
    fs::write(config, "").unwrap();
    assert_eq!(check(&[]), Vec::<Value>::new());
    assert_eq!(check(&["--staged"]), hits);
}
