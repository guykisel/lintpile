//! Auxiliary writers must not modify selected files, even on a clean check.
use super::{command, fs, run, run_json, TestRepo, Value};

#[test]
fn working_outputs_guard_the_actual_selection_before_any_write() {
    let policy = b"[workspace]\nvcs='git'\ninclude=['*.json']\n[telemetry]\nenabled=true\njsonl_path='events.jsonl'\n";
    let name = "dialogue.json";
    let repo = TestRepo::new(&[("lintpile.toml", policy.as_slice()), (name, b"{}\n")]);
    let root = repo.root();
    repo.git(&["add", "lintpile.toml", name]);
    repo.commit_fixture("base");
    let working = b"{\"line\":\"Ready\"}\n";
    repo.write_files(&[(name, working)]);
    let input = root.join(name);
    fs::hard_link(&input, root.join("alias.log")).unwrap();
    fs::write(root.join("prior.log"), "previous report").unwrap();
    let index = root.join(".git/index");
    let before = fs::read(&index).unwrap();
    for selection in [vec![name], vec![], vec!["--changed"]] {
        let mut args = vec!["check", "--format", "json"];
        args.extend(selection);
        for (report, baseline, role) in [
            ("./dialogue.json", "new.log", "--output"),
            ("alias.log", "new.log", "--output"),
            ("prior.log", "alias.log", "--write-baseline"),
        ] {
            for _ in 0..2 {
                let result = command(root)
                    .args(&args)
                    .args(["--output", report, "--write-baseline", baseline])
                    .output()
                    .unwrap();
                let error = String::from_utf8(result.stderr).unwrap();
                assert_eq!(fs::read(&input).unwrap(), working);
                assert_eq!(result.status.code(), Some(2), "{error}");
                assert!(error.contains(role) && error.contains(name), "{error}");
                assert!(!error.contains("Ready"));
                assert_eq!(
                    fs::read(root.join("prior.log")).unwrap(),
                    b"previous report"
                );
                assert!(!root.join("new.log").exists());
                assert!(!root.join("events.jsonl").exists());
                assert_eq!(fs::read(root.join("lintpile.toml")).unwrap(), policy);
                assert_eq!(fs::read(&index).unwrap(), before);
            }
        }
    }
    for _ in 0..2 {
        run(
            root,
            &[
                "check",
                "--format",
                "json",
                "--output",
                "prior.log",
                "--write-baseline",
                "new.log",
            ],
            0,
        );
    }
    let read =
        |name: &str| serde_json::from_slice::<Value>(&fs::read(root.join(name)).unwrap()).unwrap();
    assert_eq!(read("prior.log")["metrics"]["cache_hits"], 1);
    // A cached clean input still needs protection. No third telemetry record.
    run(root, &["check", "--output", "alias.log"], 2);
    assert_eq!(read("new.log")["fingerprints"], serde_json::json!({}));
    assert_eq!(
        fs::read_to_string(root.join("events.jsonl"))
            .unwrap()
            .lines()
            .count(),
        2
    );
    assert_eq!(fs::read(input).unwrap(), working);
}

#[test]
fn check_can_skip_configured_telemetry_without_changing_enforcement() {
    let repo = TestRepo::new(&[("hero.txt", b"hero".as_slice())]);
    let root = repo.root();
    fs::write(
        root.join("lintpile.toml"),
        "[telemetry]\nenabled=true\njsonl_path='metrics.jsonl'\n",
    )
    .unwrap();
    let sink = root.join("metrics.jsonl");
    let mut args = vec![
        "check",
        "--no-cache",
        "--format",
        "json",
        "--fail-on",
        "warning",
        "hero.txt",
    ];
    args.push("--no-telemetry");
    let quiet = run_json(root, &args, 1);
    assert!(!sink.exists());
    args.pop();
    let normal = run_json(root, &args, 1);
    let saved = fs::read(&sink).unwrap();
    let recorded: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(recorded["enforcement"], "block");
    assert_eq!(quiet["diagnostics"], normal["diagnostics"]);
    assert_eq!(quiet["metrics"]["enforcement"], "block");
    args.extend(["--no-telemetry", "--stats", "--shadow"]);
    let shadow = run_json(root, &args, 0);
    assert_eq!(shadow["diagnostics"], normal["diagnostics"]);
    assert_eq!(fs::read(sink).unwrap(), saved);
}

#[test]
fn telemetry_alias_refuses_before_edits_but_previews_and_disabled_sinks_are_inert() {
    let repo = TestRepo::new(&[("hero.txt", b"hero".as_slice())]);
    let root = repo.root();
    let source = root.join("hero.txt");
    fs::hard_link(&source, root.join("metrics.jsonl")).unwrap();
    let config = |enabled| {
        fs::write(
            root.join("lintpile.toml"),
            format!("[telemetry]\nenabled={enabled}\njsonl_path='metrics.jsonl'\n"),
        )
        .unwrap();
    };
    config(true);
    for args in [
        ["check", "--shadow", "hero.txt"],
        ["fix", "--unsafe-fixes", "hero.txt"],
    ] {
        let result = command(root).args(args).output().unwrap();
        let error = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(2), "{error}");
        assert!(
            error.contains("telemetry") && error.contains("hero.txt"),
            "{error}"
        );
        assert_eq!(fs::read(&source).unwrap(), b"hero");
    }
    run(root, &["fix", "--dry-run", "hero.txt"], 0);
    assert_eq!(fs::read(&source).unwrap(), b"hero");
    run(
        root,
        &["check", "--no-telemetry", "--shadow", "hero.txt"],
        0,
    );
    assert_eq!(fs::read(&source).unwrap(), b"hero");
    config(false);
    let report = run_json(
        root,
        &["check", "--format", "json", "--shadow", "hero.txt"],
        0,
    );
    assert_eq!(report["diagnostics"][0]["rule_id"], "files/final-newline");
    fs::remove_file(root.join("metrics.jsonl")).unwrap();
    for _ in 0..2 {
        run(root, &["fix", "--unsafe-fixes", "hero.txt"], 0);
        assert_eq!(fs::read(&source).unwrap(), b"hero\n");
    }
}

#[cfg(any(unix, windows))]
#[test]
fn selected_links_distinguish_live_aliases_missing_targets_and_resolution_errors() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;

    let dir = super::project();
    let root = dir.path();
    let report = root.join("report.log");
    fs::write(&report, "previous").unwrap();
    if let Err(error) = symlink("report.log", root.join("live")) {
        #[cfg(windows)]
        if error.raw_os_error() == Some(1314) {
            eprintln!("Skipping symlink test: {error}");
            return;
        }
        panic!("creating symlink: {error}");
    }
    symlink("missing", root.join("dangling")).unwrap();
    symlink("loop", root.join("loop")).unwrap();
    for link in ["live", "loop"] {
        let result = command(root)
            .args(["check", "--shadow", "--output", "report.log", link])
            .output()
            .unwrap();
        let error = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(2), "{error}");
        assert!(
            error.contains("selected input") && error.contains(link),
            "{error}"
        );
        assert_eq!(fs::read(&report).unwrap(), b"previous");
    }
    run(
        root,
        &[
            "check",
            "--shadow",
            "--output",
            "report.log",
            "--format",
            "json",
            "dangling",
        ],
        0,
    );
    let saved: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert_eq!(saved["metrics"]["files_scanned"], 1);
    assert!(!root.join("missing").exists());
}

#[cfg(feature = "arch")]
#[test]
fn scoped_checks_and_fixes_protect_unchanged_graph_inputs() {
    let a = br#"{"name":"A","references":["B"]}"#;
    let b = b"{\"name\":\"B\",\"references\":[\"A\"]}\n";
    let repo = TestRepo::new(&[("A.asmdef", b"{}\n".as_slice()), ("B.asmdef", b)]);
    let root = repo.root();
    // Establish the alias before Git records B's ctime. Otherwise Git diff
    // can refresh an unchanged entry while computing --changed.
    let companion = root.join("B.asmdef");
    fs::hard_link(&companion, root.join("alias.log")).unwrap();
    repo.git(&["add", "A.asmdef", "B.asmdef"]);
    repo.commit_fixture("base");
    repo.write_files(&[("A.asmdef", a)]);
    let index = root.join(".git/index");
    let before = fs::read(&index).unwrap();
    let report = root.join("prior.log");
    fs::write(&report, b"previous").unwrap();
    let configure = |sink| {
        let policy = format!("[workspace]\nvcs='git'\ncache_dir='.cache'\ninclude=['*.asmdef']\n[telemetry]\nenabled=true\njsonl_path='{sink}'\n");
        fs::write(root.join("lintpile.toml"), &policy).unwrap();
        policy
    };
    for (sink, args) in [
        (
            "events.log",
            vec![
                "check",
                "A.asmdef",
                "--output",
                "B.asmdef",
                "--write-baseline",
                "new.log",
            ],
        ),
        (
            "events.log",
            vec![
                "check",
                "--changed",
                "--output",
                "prior.log",
                "--write-baseline",
                "alias.log",
            ],
        ),
        (
            "alias.log",
            vec!["check", "A.asmdef", "--output", "prior.log"],
        ),
        ("alias.log", vec!["fix", "A.asmdef", "--unsafe-fixes"]),
    ] {
        let policy = configure(sink);
        let output = command(root).args(args).output().unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(2), "{error}");
        assert!(error.contains("B.asmdef"), "{error}");
        assert_eq!(fs::read(&companion).unwrap(), b);
        assert_eq!(fs::read(root.join("A.asmdef")).unwrap(), a);
        assert_eq!(fs::read(&report).unwrap(), b"previous");
        assert_eq!(fs::read(&index).unwrap(), before);
        assert_eq!(
            fs::read_to_string(root.join("lintpile.toml")).unwrap(),
            policy
        );
        assert!(!root.join("events.log").exists());
        assert!(!root.join("new.log").exists());
        assert!(!root.join(".cache").exists());
    }
    configure("events.log");
    let result = run_json(
        root,
        &["check", "A.asmdef", "--shadow", "--format", "json"],
        0,
    );
    assert_eq!(result["metrics"]["files_scanned"], 1);
    assert!(result["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["rule_id"] == "arch/no-circular-dependencies"));
    run(root, &["fix", "A.asmdef", "--unsafe-fixes"], 0);
    assert_eq!(
        fs::read(root.join("A.asmdef")).unwrap(),
        [a.as_slice(), b"\n"].concat()
    );
    assert_eq!(fs::read(&companion).unwrap(), b);

    // No cycle and no selected-file edits left. A silent graph still used B.
    let quiet = b"{\"name\":\"B\"}\n";
    fs::write(&companion, quiet).unwrap();
    let args = ["check", "A.asmdef", "--format", "json"];
    for _ in 0..2 {
        let clean = run_json(root, &args, 0);
        assert_eq!(clean["diagnostics"], serde_json::json!([]));
    }
    run(root, &["check", "A.asmdef", "--output", "alias.log"], 2);
    assert_eq!(fs::read(companion).unwrap(), quiet);
}

#[test]
fn changed_fix_refuses_index_telemetry_before_source_edits() {
    let repo = TestRepo::new(&[("hero.py", b"pass\n".as_slice())]);
    let root = repo.root();
    let cfg = root.join("lintpile.toml");
    let policy = "[workspace]\nvcs='git'\ninclude=['*.py']\n[telemetry]\nenabled=true\njsonl_path='alias.log'\n";
    fs::write(&cfg, policy).unwrap();
    repo.git(&["add", "hero.py", "lintpile.toml"]);
    repo.commit_fixture("base");
    let index = root.join(".git/index");
    let before = fs::read(&index).unwrap();
    fs::hard_link(&index, root.join("alias.log")).unwrap();
    let source = root.join("hero.py");
    fs::write(&source, "# edit").unwrap();
    let args = ["fix", "--changed", "--unsafe-fixes"];
    let out = command(root).args(args).output().unwrap();
    let error = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "{error}");
    assert!(
        error.contains("index") && error.contains("telemetry"),
        "{error}"
    );
    assert_eq!(fs::read(&source).unwrap(), b"# edit");
    assert_eq!(fs::read(&index).unwrap(), before);
    fs::write(cfg, policy.replace("alias.log", "events.log")).unwrap();
    run(root, &args, 0);
    assert_eq!(fs::read(&source).unwrap(), b"# edit\n");
    assert_eq!(repo.git_bytes(&["show", ":hero.py"]), b"pass\n");
}

#[test]
fn ignore_files_are_inputs_even_when_they_hide_themselves_and_all_children() {
    let repo = TestRepo::new(&[
        ("lintpile.toml", b"[workspace]\ninclude=['**/*.py']\n[telemetry]\nenabled=true\njsonl_path='events.log'\n".as_slice()),
        (".gitignore", b".gitignore\ngenerated.py\n"),
        ("hero.py", b"breakpoint()\n"),
        ("generated.py", b"breakpoint()\n"),
        ("library/.ignore", b"*\n"),
        ("library/vendor.py", b"breakpoint()\n"),
    ]);
    let root = repo.root();
    let args = ["check", "--shadow", "--format", "json"];
    let report = root.join("previous.log");
    fs::write(&report, "previous").unwrap();
    let events = root.join("events.log");
    for (name, scope) in [
        (".gitignore", None),
        ("library/.ignore", None),
        (".gitignore", Some("library")),
    ] {
        let policy = root.join(name);
        let original = fs::read(&policy).unwrap();
        let alias = root.join("alias.log");
        fs::hard_link(&policy, &alias).unwrap();
        for (out, baseline) in [("alias.log", "new.log"), ("previous.log", name)] {
            let result = command(root)
                .args(args)
                .args(scope)
                .args(["--output", out, "--write-baseline", baseline])
                .output()
                .unwrap();
            let error = String::from_utf8(result.stderr).unwrap();
            assert_eq!(result.status.code(), Some(2), "{name}: {error}");
            assert!(
                error.contains("separate") && error.contains("ignore"),
                "{error}"
            );
            assert_eq!(fs::read(&policy).unwrap(), original);
            assert_eq!(fs::read(&report).unwrap(), b"previous");
            assert!(!root.join("new.log").exists());
            assert!(!events.exists());
        }
        fs::remove_file(alias).unwrap();
    }
    for _ in 0..2 {
        let result = run_json(root, &args, 0);
        assert_eq!(result["metrics"]["files_scanned"], 1);
        let diagnostics = result["diagnostics"].as_array().unwrap();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0]["rule_id"], "smells/python-breakpoint");
        assert_eq!(diagnostics[0]["location"]["path"], "hero.py");
    }
    assert_eq!(fs::read_to_string(events).unwrap().lines().count(), 2);
}

#[test]
fn discovery_policy_is_not_a_fix_target_or_an_input_to_explicit_file_checks() {
    let dir = super::project_with(&[
        ("lintpile.toml", b"[workspace]\nvcs='none'\ninclude=['*.py']\n[telemetry]\nenabled=true\njsonl_path='alias.log'\n".as_slice()),
        ("hero.py", b"# edit"),
        (".ignore", b"generated.py\n"),
    ]);
    let root = dir.path();
    let policy = root.join(".ignore");
    let alias = root.join("alias.log");
    fs::hard_link(&policy, &alias).unwrap();
    let args = ["fix", "--unsafe-fixes"];
    let out = command(root).args(args).output().unwrap();
    let error = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "{error}");
    assert!(
        error.contains("telemetry") && error.contains(".ignore"),
        "{error}"
    );
    assert_eq!(fs::read(&policy).unwrap(), b"generated.py\n");
    assert_eq!(fs::read(root.join("hero.py")).unwrap(), b"# edit");
    fs::remove_file(alias).unwrap();
    run(root, &args, 0);
    assert_eq!(fs::read(root.join("hero.py")).unwrap(), b"# edit\n");
    assert_eq!(fs::read(&policy).unwrap(), b"generated.py\n");
    // A direct file check does not walk its directory. With no graph
    // expansion, even the sibling policy file is not a discovery input.
    run(
        root,
        &[
            "check", "hero.py", "--format", "json", "--output", ".ignore",
        ],
        0,
    );
    let result: Value = serde_json::from_slice(&fs::read(&policy).unwrap()).unwrap();
    assert_eq!(result["metrics"]["files_scanned"], 1);
}

#[test]
fn git_exclusion_inputs_survive_working_and_changed_writers() {
    let repo = TestRepo::new(&[
        ("lintpile.toml", b"[workspace]\nvcs='git'\ninclude=['**/*.py']\n[telemetry]\nenabled=true\njsonl_path='events.log'\n".as_slice()),
        ("src/hero.py", b"pass\n"),
    ]);
    repo.git(&["add", "src/hero.py", "lintpile.toml"]);
    repo.commit_fixture("base");
    let dir = super::project();
    let linked = dir.path().join("linked");
    repo.git(&["worktree", "add", "--detach", linked.to_str().unwrap()]);
    let exclude = repo.root().join(".git/info/exclude");
    fs::create_dir_all(exclude.parent().unwrap()).unwrap();
    for root in [repo.root(), linked.as_path()] {
        let source = root.join("src/hero.py");
        fs::write(&source, "breakpoint()\n").unwrap();
        fs::write(root.join("src/generated.py"), "breakpoint()\n").unwrap();
        for (path, scope) in [
            (exclude.clone(), None),
            (exclude.clone(), Some("--changed")),
            (root.join(".gitignore"), Some("--changed")),
            (root.join("src/.gitignore"), Some("--changed")),
        ] {
            let original = b".gitignore\ngenerated.py\n";
            fs::write(&path, original).unwrap();
            let alias = root.join("alias.log");
            fs::hard_link(&path, &alias).unwrap();
            let prior = root.join("previous.log");
            fs::write(&prior, "previous").unwrap();
            let events = root.join("events.log");
            let args = ["check", "--shadow", "--format", "json"];
            for (out, baseline) in [
                ("alias.log", "fresh.log"),
                ("previous.log", path.to_str().unwrap()),
            ] {
                let result = command(root)
                    .args(args)
                    .args(scope)
                    .args(["--output", out, "--write-baseline", baseline])
                    .output()
                    .unwrap();
                let err = String::from_utf8(result.stderr).unwrap();
                assert_eq!(result.status.code(), Some(2), "{path:?} {scope:?} {err}");
                assert!(
                    err.contains("separate") && !err.contains("generated.py"),
                    "{err}"
                );
                assert_eq!(fs::read(&path).unwrap(), original);
                assert_eq!(fs::read(&source).unwrap(), b"breakpoint()\n");
                assert_eq!(fs::read(&prior).unwrap(), b"previous");
                assert!(!events.exists());
                assert!(!root.join("fresh.log").exists());
            }
            fs::remove_file(alias).unwrap();
            let check: Vec<_> = args.into_iter().chain(scope).collect();
            let result = run_json(root, &check, 0);
            assert_eq!(result["metrics"]["files_scanned"], 1);
            assert_eq!(
                result["diagnostics"][0]["rule_id"],
                "smells/python-breakpoint"
            );
            assert_eq!(
                std::path::Path::new(
                    result["diagnostics"][0]["location"]["path"]
                        .as_str()
                        .unwrap()
                ),
                std::path::Path::new("src/hero.py")
            );
            assert_eq!(fs::read(&path).unwrap(), original);
            fs::remove_file(events).unwrap();
            fs::remove_file(path).unwrap();
        }
    }
}

#[test]
fn changed_fix_protects_clean_tracked_gitignore_with_literal_pathspecs() {
    let repo = TestRepo::new(&[
        ("lintpile.toml", b"[workspace]\nvcs='git'\ninclude=['**/*.py']\n[telemetry]\nenabled=true\njsonl_path='events.log'\n".as_slice()),
        ("src/hero.py", b"pass\n"),
        ("src/.gitignore", b"generated.py\n"),
    ]);
    let root = repo.root();
    let policy = root.join("src/.gitignore");
    let events = root.join("events.log");
    fs::hard_link(&policy, &events).unwrap();
    repo.git(&["add", "lintpile.toml", "src"]);
    repo.commit_fixture("base");
    let source = root.join("src/hero.py");
    fs::write(&source, "# edit").unwrap();
    let args = ["fix", "--changed", "--unsafe-fixes"];
    let out = command(root)
        .env("GIT_LITERAL_PATHSPECS", "1")
        .args(args)
        .output()
        .unwrap();
    let error = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "{error}");
    assert!(
        error.contains("telemetry") && error.contains(".gitignore"),
        "{error}"
    );
    assert_eq!(fs::read(&source).unwrap(), b"# edit");
    assert_eq!(fs::read(&policy).unwrap(), b"generated.py\n");
    fs::remove_file(events).unwrap();
    run(root, &args, 0);
    assert_eq!(fs::read(&source).unwrap(), b"# edit\n");
    assert_eq!(fs::read(&policy).unwrap(), b"generated.py\n");
}

#[test]
fn global_excludes_are_protected_by_the_resolver_that_selected_files() {
    let repo = TestRepo::new(&[
        ("lintpile.toml", b"[workspace]\nvcs='git'\ninclude=['*.py']\n[telemetry]\nenabled=true\njsonl_path='events.log'\n".as_slice()),
        ("hero.py", b"pass\n"),
    ]);
    repo.git(&["add", "hero.py", "lintpile.toml"]);
    repo.commit_fixture("base");
    repo.write_files(&[
        ("hero.py", b"breakpoint()\n"),
        ("generated.py", b"breakpoint()\n"),
    ]);
    let root = repo.root();
    let home = super::project();
    let global = home.path().join("config");
    let xdg = home.path().join("xdg");
    let fallback = xdg.join("git/ignore");
    fs::create_dir_all(fallback.parent().unwrap()).unwrap();
    let configured = home.path().join("custom.ignore");
    let rules = b"generated.py\n";
    let invoke = |scope: Option<&str>, report: &str, baseline: &str| {
        command(root)
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .env("GIT_CONFIG_GLOBAL", &global)
            .env("XDG_CONFIG_HOME", &xdg)
            .args([
                "check",
                "--no-cache",
                "--shadow",
                "--format",
                "json",
                "--output",
                report,
                "--write-baseline",
                baseline,
            ])
            .args(scope)
            .output()
            .expect("check with disposable global policy")
    };
    let events = root.join("events.log");
    let prior = root.join("previous.log");
    let alias = root.join("alias.log");
    for (settings, active, unused) in [
        ("", &fallback, &configured),
        (
            "[core]\nexcludesFile = ~/custom.ignore\n",
            &configured,
            &fallback,
        ),
    ] {
        fs::write(&global, settings).unwrap();
        fs::write(active, rules).unwrap();
        fs::hard_link(active, &alias).unwrap();
        let selector = root.join("selector.log");
        fs::hard_link(&global, &selector).unwrap();
        for scope in [None, Some("--changed")] {
            fs::write(&prior, "previous").unwrap();
            let mut conflicts = vec![
                ("alias.log", "fresh.log"),
                ("previous.log", active.to_str().unwrap()),
            ];
            if !settings.is_empty() {
                conflicts.push(("selector.log", "fresh.log"));
            }
            for (report, baseline) in conflicts {
                let out = invoke(scope, report, baseline);
                let error = String::from_utf8(out.stderr).unwrap();
                assert_eq!(out.status.code(), Some(2), "{scope:?} {active:?}: {error}");
                assert!(
                    error.contains("separate") && !error.contains("generated.py"),
                    "{error}"
                );
                assert_eq!(fs::read(active).unwrap(), rules);
                assert_eq!(fs::read(&global).unwrap(), settings.as_bytes());
                assert_eq!(fs::read(&prior).unwrap(), b"previous");
                assert!(!events.exists());
                assert!(!root.join("fresh.log").exists());
            }
            // A lower priority or unconfigured path is not an input.
            fs::write(unused, "previous").unwrap();
            for _ in 0..2 {
                let out = invoke(scope, unused.to_str().unwrap(), "separate.log");
                assert!(out.status.success(), "{out:?}");
                let report: Value = serde_json::from_slice(&fs::read(unused).unwrap()).unwrap();
                assert_eq!(report["metrics"]["files_scanned"], 1);
                assert_eq!(report["diagnostics"][0]["location"]["path"], "hero.py");
                assert_eq!(fs::read(active).unwrap(), rules);
            }
            assert_eq!(fs::read_to_string(&events).unwrap().lines().count(), 2);
            fs::remove_file(&events).unwrap();
        }
        fs::remove_file(&alias).unwrap();
        fs::remove_file(selector).unwrap();
    }
}

#[test]
fn changed_fix_uses_effective_git_excludes_not_a_config_command_override() {
    let repo = TestRepo::new(&[
        ("lintpile.toml", b"[workspace]\nvcs='git'\ninclude=['*.py']\n[telemetry]\nenabled=true\njsonl_path='events.log'\n".as_slice()),
        ("hero.py", b"pass\n"),
        ("local policy", b"generated.py\n"),
        ("other.config", b"[core]\nexcludesFile = unused.ignore\n"),
    ]);
    let root = repo.root();
    let policy = root.join("local policy");
    let events = root.join("events.log");
    fs::hard_link(&policy, &events).unwrap();
    repo.git(&["config", "core.excludesFile", "local policy"]);
    repo.git(&["add", "hero.py", "lintpile.toml"]);
    repo.commit_fixture("base");
    let source = root.join("hero.py");
    fs::write(&source, "# edit").unwrap();
    fs::write(root.join("generated.py"), "# generated").unwrap();
    let invoke = || {
        command(root)
            .env("GIT_CONFIG", root.join("other.config"))
            .args(["fix", "--changed", "--unsafe-fixes"])
            .output()
            .expect("changed fix")
    };
    let out = invoke();
    let error = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "{error}");
    assert!(
        error.contains("telemetry") && error.contains("separate"),
        "{error}"
    );
    assert_eq!(fs::read(&source).unwrap(), b"# edit");
    assert_eq!(fs::read(&policy).unwrap(), b"generated.py\n");
    fs::remove_file(events).unwrap();
    let out = invoke();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(fs::read(&source).unwrap(), b"# edit\n");
    assert_eq!(fs::read(root.join("generated.py")).unwrap(), b"# generated");
    assert_eq!(fs::read(&policy).unwrap(), b"generated.py\n");
}

#[test]
fn scoped_checks_protect_git_config_and_its_includes_before_publication() {
    let repo = TestRepo::new(&[
        (
            "lintpile.toml",
            b"[workspace]\nvcs='git'\ninclude=['*.py']\n".as_slice(),
        ),
        ("hero.py", b"pass\n"),
    ]);
    repo.git(&["add", "hero.py", "lintpile.toml"]);
    repo.commit_fixture("base");
    repo.write_files(&[("hero.py", b"breakpoint()\n")]);
    repo.git(&["add", "hero.py"]);
    let root = repo.root();
    let home = super::project();
    let global = home.path().join("config");
    let included = home.path().join("shared settings");
    let empty = home.path().join("empty");
    let directive = b"[includeIf \"onbranch:main\"]\npath = shared settings\npath = empty\n";
    let policy = b"[core]\nexcludesFile = private-value\n";
    fs::write(&global, directive).unwrap();
    fs::write(&empty, b"# comment").unwrap();
    fs::hard_link(&empty, root.join("empty.log")).unwrap();
    fs::write(&included, policy).unwrap();
    fs::hard_link(&included, root.join("alias.log")).unwrap();
    for scope in ["--changed", "--staged"] {
        for report in ["empty.log", "alias.log", global.to_str().unwrap()] {
            let out = command(root)
                .env("GIT_CONFIG_GLOBAL", &global)
                .args([
                    "check",
                    scope,
                    "--shadow",
                    "--no-cache",
                    "--output",
                    report,
                    "--write-baseline",
                    "fresh.log",
                ])
                .output()
                .unwrap();
            let error = String::from_utf8(out.stderr).unwrap();
            assert_eq!(out.status.code(), Some(2), "{error}");
            assert!(
                error.contains("VCS configuration") && !error.contains("private-value"),
                "{error}"
            );
            assert_eq!(fs::read(&empty).unwrap(), b"# comment");
            assert_eq!(fs::read(&global).unwrap(), directive);
            assert_eq!(fs::read(&included).unwrap(), policy);
            assert!(!root.join("fresh.log").exists());
        }
    }
}

#[test]
fn git_config_roots_are_inputs_even_without_keys() {
    let repo = TestRepo::new(&[
        (
            "lintpile.toml",
            b"[workspace]\nvcs='git'\ninclude=['*.py']\n".as_slice(),
        ),
        ("hero.py", b"pass\n"),
    ]);
    repo.git(&["add", "hero.py", "lintpile.toml"]);
    repo.commit_fixture("base");
    repo.write_files(&[("hero.py", b"breakpoint()\n")]);
    let root = repo.root();
    let home = super::project();
    let user = home.path().join(".gitconfig");
    let xdg = home.path().join("git/config");
    let system = home.path().join("system config");
    let global = home.path().join("external config");
    fs::create_dir(home.path().join("git")).unwrap();
    let original = b"# private setting\n";
    for file in [&global, &system, &user, &xdg] {
        fs::write(file, original).unwrap();
    }
    let index = root.join(".git/index");
    let before = fs::read(&index).unwrap();
    let invoke = |redirected, report: &std::path::Path| {
        let mut cmd = command(root);
        cmd.env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .env("GIT_CONFIG_SYSTEM", &system)
            .env_remove("GIT_CONFIG_NOSYSTEM")
            .env_remove("GIT_CONFIG_GLOBAL");
        if redirected {
            cmd.env("GIT_CONFIG_GLOBAL", &global);
        }
        cmd.args([
            "check",
            "--changed",
            "--no-cache",
            "--shadow",
            "--format",
            "json",
            "--output",
        ])
        .arg(report)
        .args(["--write-baseline", "fresh.log"])
        .output()
        .unwrap()
    };
    let alias = root.join("report.log");
    for (file, redirected) in [
        (&global, true),
        (&system, true),
        (&user, false),
        (&xdg, false),
    ] {
        fs::hard_link(file, &alias).unwrap();
        let out = invoke(redirected, &alias);
        let error = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(2), "{error}");
        assert!(
            error.contains("VCS configuration") && !error.contains("private setting"),
            "{error}"
        );
        assert_eq!(fs::read(file).unwrap(), original);
        assert_eq!(fs::read(&index).unwrap(), before);
        assert!(!root.join("fresh.log").exists());
        fs::remove_file(&alias).unwrap();
    }
    // The explicit override replaces both user paths for Git. Neither a
    // disabled config nor a neighboring file is protected by directory.
    for output in [user, home.path().join("neighbor")] {
        let out = invoke(true, &output);
        assert!(out.status.success(), "{out:?}");
        let report: Value = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
        assert_eq!(report["metrics"]["files_scanned"], 1);
        assert_eq!(report["diagnostics"][0]["location"]["path"], "hero.py");
        fs::remove_file(root.join("fresh.log")).unwrap();
    }
}
