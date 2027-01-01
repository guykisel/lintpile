use super::{command, fs, init_git, project, project_with, rule, run, run_json, Path, Value};

pub(super) fn rejected(root: &Path, args: &[&str], reason: &str) {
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
fn unnamed_yaml_cannot_bypass_selectors_or_replace_a_baseline() {
    let sibling = rule("save", "save()", "pass");
    let gated = "language: Python
severity: warning
message: debug
rule: {pattern: 'debug()'}
files: ['Editor/*.py']
lintpile:
  requires: {unreal: '>=5.4'}
";
    let named = format!("{sibling}---\nid: team/debug\n{gated}");
    let dir = super::project_with(&[
        ("game.py", "debug()\n"),
        ("approved.json", "original"),
        ("rules/checks.yaml", &named),
    ]);
    let root = dir.path();
    run(root, &["check", "game.py"], 0);

    fs::write(
        root.join("rules/checks.yaml"),
        format!("{sibling}---\n{gated}"),
    )
    .unwrap();
    rejected(root, &["rules"], "nonblank");
    rejected(
        root,
        &["check", "--write-baseline", "approved.json", "game.py"],
        "nonblank",
    );
    assert_eq!(fs::read(root.join("approved.json")).unwrap(), b"original");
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
    let base = rule("demo", "old()", "pass") + "  maturity: stable\n";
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
    assert_eq!(policy["maturity"], "unassessed");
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

#[test]
fn unreal_namespace_policy_distinguishes_headers_from_implementation_files() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("lintpile.toml"), "[targets]\nunreal='5.4'\n").unwrap();
    let header = [("unreal/cpp-using-namespace-header", 1)];
    super::common::assert_rule_routes(
        root,
        "using namespace Game;\nvoid Local(){ using namespace Game; }\n",
        1,
        &[
            ("Source/Game/Api.h", &header),
            ("Source/Game/Api.hh", &header),
            ("Source/Game/Api.hpp", &header),
            ("Source/Game/Api.cpp", &[]),
            // Add .hxx when language detection supports it (#1009).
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
    let explain = run_json(root, &["explain", "test/demo", "--format", "json"], 0);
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
        let report = run_json(root, &cmd, exit);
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
        let report = run_json(root, &args, exit);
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
        let report = run_json(root, &args, 0);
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

#[test]
fn project_cpp_rules_use_tick_scope_and_direct_calls_independently() {
    let source = include_str!("../../../../examples/cpp-matchers/tests/frame.cpp");
    let dir = project_with(&[
        (
            "lintpile.toml",
            include_str!("../../../../examples/cpp-matchers/lintpile.toml"),
        ),
        (
            "rules/frame.yaml",
            include_str!("../../../../examples/cpp-matchers/rules/frame.yaml"),
        ),
        ("tests/frame.cpp", source),
    ]);
    run(dir.path(), &["test-rules", "tests"], 0);
    let report = run_json(dir.path(), &["check", "--no-cache", "--format", "json"], 0);
    let calls: Vec<_> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| {
            let span: lintpile_core::Span =
                serde_json::from_value(hit["location"]["span"].clone()).unwrap();
            (
                hit["rule_id"].as_str().unwrap(),
                &source[span.start..span.end],
            )
        })
        .collect();
    assert_eq!(
        calls,
        [
            ("project/tick-rebuild", "cache.Rebuild()"),
            ("project/blocking-flush", "FlushAsyncLoading()"),
            (
                "project/blocking-flush",
                ":: /* global */ FlushAsyncLoading()"
            ),
        ]
    );
}

#[test]
// The C++ fixtures also assert native Unreal findings.
#[cfg(feature = "unreal")]
fn published_yaml_matches_the_embedded_packs() {
    // Only load publishable roots. Repository rules and downstream overrides
    // need not have any embedded counterpart.
    let dir = project();
    let root = dir.path();
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates");
    let smells = crates.join("lintpile-smells/src/patterns");
    let unreal = crates.join("lintpile-unreal/src/cpp/patterns");
    let smells = smells.to_str().expect("smells pack path");
    let unreal = unreal.to_str().expect("Unreal pack path");

    // The disk audit sees additions even before they have a fixture. Each ID
    // should have exactly one embedded origin followed by its source file.
    let report = run_json(
        root,
        &[
            "lint-rules",
            "--format",
            "json",
            "--rule-dir",
            smells,
            "--rule-dir",
            unreal,
            smells,
            unreal,
        ],
        0,
    );
    let rules = report["rules"].as_object().expect("audited YAML rules");
    assert!(!rules.is_empty());
    for (id, rule) in rules {
        let origins = rule["origins"].as_array().expect("rule origins");
        let [builtin, disk] = origins.as_slice() else {
            panic!("{id}: check the pack's embedded source membership: {origins:?}");
        };
        let file = Path::new(disk.as_str().expect("source path"));
        let expected = [(smells, "ai-smells"), (unreal, "unreal")]
            .into_iter()
            .find_map(|(pack, prefix)| {
                let relative = file.strip_prefix(pack).ok()?;
                Some(format!("builtin:{prefix}/{}", relative.display()).replace('\\', "/"))
            })
            .unwrap_or_else(|| panic!("{id}: unexpected source {disk}"));
        assert_eq!(builtin, &expected, "{id}: {disk}");
    }
    for finding in report["findings"].as_array().expect("audit findings") {
        assert!(
            !matches!(
                finding["code"].as_str(),
                Some(
                    "rule-audit/override"
                        | "rule-audit/missing-positive"
                        | "rule-audit/missing-negative"
                )
            ),
            "{finding}"
        );
    }

    // Now exercise the same fixtures without loading any definitions from disk.
    run(root, &["test-rules", smells, unreal], 0);
}

fn install_rule(root: &Path, id: &str, pattern: &str) {
    let yaml = format!("id: {id}\nlanguage: Python\nseverity: error\nmessage: studio sentinel\nrule: {{pattern: '{pattern}'}}\n");
    fs::write(root.join("rules/test.yaml"), yaml).expect("install project rule");
}

#[test]
fn a_native_hit_cannot_supply_an_unrelated_yaml_fixture() {
    let dir = project_with(&[
        ("rules/test.yaml", ""),
        (
            "tests/probe.py",
            "import pdb\n# lintpile-exact: smells/python-debugger-call 0..15\npdb.set_trace()\n",
        ),
    ]);
    let root = dir.path();
    let id = "smells/python-debugger-call";
    install_rule(root, id, "missing()");
    rejected(root, &["test-rules", "tests"], id);
    rejected(
        root,
        &["test-rules", "tests", "--format", "json"],
        "Python debugger calls",
    );
    let audit = run_json(
        root,
        &["lint-rules", "tests", "--exclusions", "--format", "json"],
        1,
    );
    assert_eq!(audit["findings"][0]["code"], "rule-audit/duplicate-id");
    assert_eq!(audit["findings"][0]["rule_id"], id);
    assert_eq!(audit["fixtures"], 0);
    assert_eq!(audit["rules"], serde_json::json!({}));
    install_rule(root, id, "pdb.set_trace()");
    run(root, &["--no-builtin-rules", "test-rules", "tests"], 0);
}

#[test]
fn disabling_a_native_rule_cannot_hide_a_studio_error() {
    let dir = project_with(&[
        ("hero.py", "import pdb\npdb.set_trace()\n"),
        ("saved.json", "original"),
        ("rules/test.yaml", ""),
    ]);
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[rules]\n'files/final-newline'='off'\n[policy]\nfail_on_categories=[]\n",
    )
    .unwrap();
    install_rule(root, "files/final-newline", "pdb.set_trace()");
    for args in [
        &["rules"][..],
        &["explain", "files/final-newline"],
        &[
            "check",
            "--shadow",
            "--write-baseline",
            "saved.json",
            "hero.py",
        ],
        &["--strict-rule-ids", "fix", "hero.py"],
    ] {
        rejected(root, args, "duplicate rule ID");
    }
    assert_eq!(fs::read(root.join("saved.json")).unwrap(), b"original");
    install_rule(root, "studio/debug", "pdb.set_trace()");
    let report = run_json(root, &["check", "hero.py", "--format", "json"], 1);
    assert!(report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["rule_id"] == "studio/debug"));
}

#[test]
fn catalog_and_explain_share_maturity_not_confidence() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let file = root.join("rules/test.yaml");
    let first = rule("experiment", "trace()", "pass");
    let second = rule("heuristic", "say()", "pass");
    let definitions = format!(
        "{first}  maturity: experimental\n---\n{second}  confidence: medium\n  maturity: stable\n"
    );
    fs::write(&file, definitions).unwrap();
    let list = run_json(root, &["rules", "--format", "json"], 0);
    let human = run(root, &["rules"], 0);
    for (id, maturity, confidence) in [
        ("test/experiment", "experimental", "high"),
        ("test/heuristic", "stable", "medium"),
        ("smells/python-debugger-call", "preview", "medium"),
        ("smells/rust-dbg-macro", "preview", "high"),
        ("smells/rust-todo-macro", "unassessed", "high"),
    ] {
        let entry = list
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap();
        let explain = run_json(root, &["explain", id, "--format", "json"], 0);
        for item in [entry, &explain] {
            assert_eq!(item["maturity"], maturity, "{id}");
            assert_eq!(item["confidence"], confidence, "{id}");
        }
        assert!(human.lines().any(
            |line| line.starts_with(id) && line.split_whitespace().any(|word| word == maturity)
        ));
        assert!(run(root, &["explain", id], 0).lines().any(|line| line
            .strip_prefix("Maturity:")
            .is_some_and(|v| v.trim() == maturity)));
    }
    for bad in ["previeww", "null", "Stable"] {
        fs::write(&file, format!("{first}  maturity: {bad}\n")).unwrap();
        rejected(
            root,
            &["rules"],
            "invalid metadata for rule test/experiment",
        );
    }
}
