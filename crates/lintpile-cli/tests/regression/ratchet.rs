use super::{command, fs, init_git, project, rule, run, run_json, Value};

#[test]
fn reports_cannot_replace_active_or_new_baselines() {
    let dir = project();
    let root = dir.path();
    let cwd = root.join("Source");
    fs::create_dir(&cwd).unwrap();
    fs::write(cwd.join("hero.txt"), "hero").unwrap();
    let base = root.join("approved.json");
    run(
        root,
        &[
            "check",
            "Source/hero.txt",
            "--shadow",
            "--write-baseline",
            "approved.json",
        ],
        0,
    );
    let original = fs::read(&base).unwrap();
    fs::hard_link(&base, root.join("alias.json")).unwrap();
    let reject = |flags: &[&str], report: &str| {
        let result = command(&cwd)
            .args(["check", "hero.txt", "--shadow", "--format", "json"])
            .args(flags)
            .args(["--output", report])
            .output()
            .unwrap();
        let error = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(2), "{flags:?} {report}: {error}");
        assert!(
            error.contains("--output") && error.contains("baseline"),
            "{error}"
        );
        assert!(!error.contains("Wrote baseline"));
        assert_eq!(fs::read(&base).unwrap(), original);
        assert_eq!(fs::read(root.join("alias.json")).unwrap(), original);
    };
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("Source", root.join("linked")).unwrap();
        reject(&["--write-baseline", "new.json"], "../linked/new.json");
        std::os::unix::fs::symlink("new.json", cwd.join("dangling")).unwrap();
        reject(&["--write-baseline", "new.json"], "dangling");
    }
    #[cfg(windows)]
    for report in ["NEW.json", "new.json.", "new.json::$DATA", "NEW~1.JSO"] {
        reject(&["--write-baseline", "new.json"], report);
        assert!(!cwd.join("new.json").exists());
    }
    for report in ["new.json", "../Source/new.json"] {
        reject(&["--write-baseline", "new.json"], report);
        assert!(!cwd.join("new.json").exists());
    }
    for (snapshot, report) in [
        ("new.json", "../new.json"),
        ("base2.json", "hero~report.json"),
    ] {
        run(
            &cwd,
            &[
                "check",
                "hero.txt",
                "--shadow",
                "--format",
                "json",
                "--write-baseline",
                snapshot,
                "--output",
                report,
            ],
            0,
        );
        let fresh: Value = serde_json::from_slice(&fs::read(cwd.join(snapshot)).unwrap()).unwrap();
        assert_eq!(fresh["fingerprints"].as_object().unwrap().len(), 1);
        let output: Value = serde_json::from_slice(&fs::read(cwd.join(report)).unwrap()).unwrap();
        assert_eq!(output["diagnostics"][0]["rule_id"], "files/final-newline");
    }
    for flags in [
        &["--write-baseline", "../approved.json"][..],
        &["--baseline", "approved.json"],
        &[],
    ] {
        if flags.is_empty() {
            fs::write(
                root.join("lintpile.toml"),
                "[workspace]\nbaseline='approved.json'\n",
            )
            .unwrap();
        }
        for report in [
            "../approved.json",
            "../Source/../approved.json",
            "../alias.json",
        ] {
            reject(flags, report);
        }
        if flags.contains(&"--write-baseline") {
            // A successful refresh can legitimately change inventory provenance.
            // The distinct-output write above uses a separate, fresh baseline.
            continue;
        }
        let mut args = vec!["check", "hero.txt", "--shadow", "--format", "json"];
        args.extend(flags);
        args.extend(["--output", "approved.json"]);
        run(&cwd, &args, 0);
        let report: Value =
            serde_json::from_slice(&fs::read(cwd.join("approved.json")).unwrap()).unwrap();
        assert_eq!(report["metrics"]["diagnostics_baselined"], 1);
        assert_eq!(fs::read(&base).unwrap(), original);
    }
    assert_eq!(fs::read(cwd.join("hero.txt")).unwrap(), b"hero");
}

// The Kelvin sign and ASCII K coexist on NTFS and Linux but lowercase to k.
#[cfg(all(feature = "files", any(windows, target_os = "linux")))]
#[test]
fn nested_collision_uses_one_allowance_across_scan_modes() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    fs::write(root.join("lintpile.toml"), "[workspace]\nvcs='git'\n").unwrap();
    fs::create_dir(root.join("Art")).unwrap();
    let paths = ["Art/K.txt", "Art/\u{212a}.txt"];
    fs::write(root.join(paths[0]), "one\n").unwrap();
    git(&["add", "lintpile.toml", paths[0]]);
    super::commit_fixture(&git, "base");
    fs::write(root.join(paths[0]), "updated\n").unwrap();
    fs::write(root.join(paths[1]), "two\n").unwrap();
    git(&["add", "Art"]);

    let outside = tempfile::tempdir().unwrap();
    let baseline = outside.path().join("approved.json");
    let baseline = baseline.to_str().unwrap();
    let args = ["check", "--no-cache", "--format", "json"];
    let scan = |extra: &[&str], code| run_json(root, &[&args[..], extra].concat(), code);
    let full = scan(&["--write-baseline", baseline], 1);
    for scope in [&[][..], &paths, &["--staged"]] {
        let report = scan(scope, 1);
        let hits = report["diagnostics"].as_array().unwrap();
        assert_eq!(hits.len(), 1);
        let hit = &hits[0];
        assert_eq!(hit["rule_id"], "files/cross-platform-path");
        assert_eq!(hit["fingerprint"], full["diagnostics"][0]["fingerprint"]);
        for (pointer, path) in [
            ("/location/path", paths[0]),
            ("/related/0/location/path", paths[1]),
        ] {
            assert_eq!(
                hit.pointer(pointer)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .replace('\\', "/"),
                path
            );
        }
        let filtered = scan(&[&["--baseline", baseline], scope].concat(), 0);
        assert_eq!(filtered["metrics"]["diagnostics_baselined"], 1);
        // A workspace finding consumes one allowance, not one per participant.
        let rule = "files/cross-platform-path";
        assert_eq!(
            report["metrics"]["rule_occurrences"][rule],
            serde_json::json!({
                "eligible":1,"suppressed":0,"baselined":0,"emitted":1
            })
        );
        assert_eq!(
            filtered["metrics"]["rule_occurrences"][rule],
            serde_json::json!({
                "eligible":1,"suppressed":0,"baselined":1,"emitted":0
            })
        );
    }
}

// Requires a filesystem that preserves canonically equivalent names.
#[cfg(all(feature = "files", any(windows, target_os = "linux")))]
#[test]
fn nfc_allowance_only_suppresses_the_reviewed_group() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[linters.files]\ncheck_nfc_collisions=true\n",
    )
    .unwrap();
    let art = root.join("Art");
    fs::create_dir(&art).unwrap();
    let a = art.join("e\u{301}n\u{303}.txt");
    let b = art.join("e\u{301}ñ.txt");
    let c = art.join("éñ.txt");
    fs::write(a, "one\n").unwrap();
    fs::write(&b, "two\n").unwrap();
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().join("approved.json");
    let baseline = file.to_str().unwrap();
    run(root, &["check", "--write-baseline", baseline], 1);
    let filtered = ["check", "--baseline", baseline, "--format", "json"];
    let visible = |others| {
        let report = run_json(root, &filtered, 1);
        let hits = report["diagnostics"].as_array().unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["rule_id"], "files/cross-platform-path");
        assert_eq!(hits[0]["related"].as_array().unwrap().len(), others);
    };
    run(root, &filtered, 0);
    fs::write(&c, "three\n").unwrap();
    visible(2);
    fs::remove_file(&c).unwrap();
    run(root, &filtered, 0);
    fs::rename(b, c).unwrap();
    visible(1);
}

#[test]
fn refreshing_a_hard_link_cannot_grant_new_baseline_allowances() {
    let dir = super::project_with(&[(
        "lintpile.toml",
        "[workspace]\nvcs='none'\ninclude=['hero.py']\n[policy]\nfail_on_categories=[]\n",
    )]);
    let root = dir.path();
    let source = root.join("hero.py");
    fs::write(&source, "pass\n").unwrap();
    let approved = root.join("approved.json");
    let current = root.join("current.json");
    run(
        root,
        &["check", "--shadow", "--write-baseline", "approved.json"],
        0,
    );
    let original = fs::read(&approved).unwrap();
    fs::hard_link(&approved, &current).unwrap();
    fs::write(&source, "breakpoint()\n").unwrap();
    let enforce = ["check", "--baseline", "approved.json", "--format", "json"];
    let before = run_json(root, &enforce, 1);
    assert_eq!(
        before["diagnostics"][0]["rule_id"],
        "smells/python-breakpoint"
    );
    let refresh = ["check", "--shadow", "--write-baseline", "current.json"];
    let output = command(root).args(refresh).output().unwrap();
    assert_eq!(fs::read(&approved).unwrap(), original);
    assert_eq!(fs::read(&current).unwrap(), original);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("hard link"));
    assert_eq!(
        run_json(root, &enforce, 1)["diagnostics"],
        before["diagnostics"]
    );

    // A separate destination supports both initial creation and refresh.
    fs::remove_file(&current).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&approved, &current).unwrap();
        run(root, &refresh, 2);
        assert_eq!(fs::read(&approved).unwrap(), original);
        fs::remove_file(&current).unwrap();
    }
    run(root, &refresh, 0);
    run(root, &["check", "--baseline", "current.json"], 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&current, fs::Permissions::from_mode(0o600)).unwrap();
    }
    fs::write(&source, "pass\n").unwrap();
    run(root, &refresh, 0);
    assert_eq!(fs::read(&current).unwrap(), original);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(current).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn baseline_diff_requires_full_confirmation_and_never_grows_allowances() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("case.py"), "pass\n").unwrap();
    run(
        root,
        &["check", "--shadow", "--write-baseline", "old.json"],
        0,
    );
    let mut data: Value =
        serde_json::from_slice(&fs::read(root.join("old.json")).unwrap()).unwrap();
    data["fingerprints"] = serde_json::json!({"a":2,"b":1,"gone":1});
    let old = data.to_string();
    fs::write(root.join("old.json"), &old).unwrap();
    data["fingerprints"] = serde_json::json!({"a":1,"b":2,"new":1});
    fs::write(root.join("current.json"), data.to_string()).unwrap();
    let mut args = vec![
        "baseline-diff",
        "old.json",
        "current.json",
        "--format",
        "json",
    ];
    let report = run_json(root, &args, 1);
    assert_eq!(report["unseen"], serde_json::json!({"a":1,"gone":1}));
    assert!(report.get("resolved").is_none());
    args.extend(["--write-ratchet", "next.json"]);
    run(root, &args, 2);
    assert!(!root.join("next.json").exists());
    args.push("--complete");
    let report = run_json(root, &args, 1);
    assert_eq!(report["resolved"], serde_json::json!({"a":1,"gone":1}));
    assert_eq!(report["introduced"], serde_json::json!({"b":1,"new":1}));
    let next: Value = serde_json::from_slice(&fs::read(root.join("next.json")).unwrap()).unwrap();
    assert_eq!(next["fingerprints"], serde_json::json!({"a":1,"b":1}));
    assert_eq!(next["fingerprints"], report["persistent"]);
    assert_eq!(next["provenance"], data["provenance"]);
    let sentinel = b"existing candidate\n";
    fs::write(root.join("next.json"), sentinel).unwrap();
    run(root, &args, 2);
    assert_eq!(fs::read(root.join("next.json")).unwrap(), sentinel);
    fs::write(root.join("next.json"), next.to_string()).unwrap();
    assert_eq!(fs::read_to_string(root.join("old.json")).unwrap(), old);
    fs::write(
        root.join("v1.json"),
        r#"{"version":1,"fingerprints":["a","b"]}"#,
    )
    .unwrap();
    run(root, &["baseline-diff", "next.json", "v1.json"], 0);
}

#[test]
fn clone_cutoff_is_not_a_repair_even_when_only_the_related_file_grows() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\ninclude=['*.py']\ncache_dir='.cache'\n\
         [policy]\nfail_on_categories=[]\nmin_fail_confidence='medium'\nfail_on_severity='warning'\n\
         [rules]\n'smells/duplicate-code-clone'='error'\n",
    )
    .unwrap();
    let body = "frame = ticks / (speed if active else 1)\n".repeat(12);
    let mut padded = format!("{body}#");
    padded.extend(std::iter::repeat_n('x', 512 * 1024 - padded.len() - 1));
    let related = root.join("A.py");
    fs::write(&related, format!("{padded}\n")).unwrap();
    fs::write(root.join("B.py"), &body).unwrap();
    let save = |name, code| {
        run_json(
            root,
            &[
                "check",
                "--require-source",
                "--write-baseline",
                name,
                "--format",
                "json",
            ],
            code,
        )
    };
    let original = save("old.json", 1);
    let hits = original["diagnostics"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["rule_id"], "smells/duplicate-code-clone");
    assert_eq!(hits[0]["location"]["path"], "B.py");
    let approved = fs::read(root.join("old.json")).unwrap();
    let reduce = [
        "baseline-diff",
        "old.json",
        "current.json",
        "--complete",
        "--write-ratchet",
        "next.json",
    ];
    fs::write(&related, format!("{padded}x\n")).unwrap();
    for hits in [1, 2] {
        let skipped = save("current.json", 0);
        assert_eq!(skipped["metrics"]["cache_hits"], hits);
        assert_eq!(skipped["diagnostics"], serde_json::json!([]));
        let preview = run(root, &reduce[..3], 0);
        assert!(preview.contains("1 unseen"), "{preview}");
        run(root, &reduce, 2);
        assert!(!root.join("next.json").exists());
        assert_eq!(fs::read(root.join("old.json")).unwrap(), approved);
    }
    fs::write(&related, "pass\n").unwrap();
    save("current.json", 0);
    run(root, &reduce, 0);
    fs::write(&related, format!("{padded}\n")).unwrap();
    run(root, &["check", "--baseline", "old.json"], 0);
    run(root, &["check", "--baseline", "next.json"], 1);
}

#[test]
fn clone_exclusions_track_which_paths_cross_the_limit_not_sizes_or_totals() {
    for (extension, setting, expected) in [
        ("py", "", 2),
        ("txt", "", 0),
        ("py", "[linters.yaml.smells]\ndetect_clones=false", 0),
        ("py", "[rules]\n'smells/duplicate-code-clone'='off'", 0),
    ] {
        let dir = project();
        let root = dir.path();
        fs::write(
            root.join("lintpile.toml"),
            format!("[workspace]\nvcs='none'\ninclude=['*.{extension}']\n{setting}\n"),
        )
        .unwrap();
        let save = |name, a, b| {
            for (file, size) in [("A", a), ("B", b)] {
                fs::write(
                    root.join(format!("{file}.{extension}")),
                    format!("#{}\n", "x".repeat(size)),
                )
                .unwrap();
            }
            run(root, &["check", "--shadow", "--write-baseline", name], 0);
        };
        let compare = ["baseline-diff", "old.json", "current.json", "--complete"];
        let large = 512 * 1024;
        save("old.json", large, 1);
        save("current.json", large + 1, 2);
        run(root, &compare, 0);
        save("current.json", 1, large);
        run(root, &compare, expected);
    }
}

#[test]
fn partial_or_incompatible_scans_cannot_authorize_reductions() {
    let dir = project();
    let root = dir.path();
    let cfg = root.join("lintpile.toml");
    let policy = "[workspace]\ncache_dir='.cache'\nexclude=['*.json','.cache/**']\n";
    fs::write(&cfg, policy).unwrap();
    fs::create_dir(root.join("rules")).unwrap();
    let pack = root.join("rules/probe.yaml");
    fs::write(&pack, rule("demo", "trace()", "pass")).unwrap();
    let source = root.join("case.py");
    fs::write(&source, "trace()\n").unwrap();
    fs::write(root.join("other.py"), "pass\n").unwrap();
    run(
        root,
        &["check", "--shadow", "--write-baseline", "old.json"],
        0,
    );
    let old = fs::read(root.join("old.json")).unwrap();
    let current = root.join("current.json");
    let candidate = root.join("next.json");
    let ratchet = [
        "baseline-diff",
        "old.json",
        "current.json",
        "--complete",
        "--write-ratchet",
        "next.json",
    ];
    let refuse = || {
        run(root, &ratchet, 2);
        assert!(!candidate.exists());
        assert_eq!(fs::read(root.join("old.json")).unwrap(), old);
    };
    let scan = ["check", "--shadow", "--write-baseline", "current.json"];
    run(
        root,
        &["check", "other.py", "--write-baseline", "current.json"],
        0,
    );
    let preview = run(root, &["baseline-diff", "old.json", "current.json"], 0);
    assert!(preview.contains("1 unseen"), "{preview}");
    refuse();
    for legacy in [
        r#"{"version":1,"fingerprints":[]}"#,
        r#"{"version":2,"fingerprints":{}}"#,
    ] {
        fs::write(&current, legacy).unwrap();
        refuse();
    }
    for extra in [
        "include=['other.py']",
        "[targets]\npython='3.12'",
        "[rules]\n'test/demo'='off'",
    ] {
        fs::write(&cfg, format!("{policy}{extra}\n")).unwrap();
        run(root, &scan, 0);
        refuse();
    }
    fs::write(&cfg, policy).unwrap();
    fs::write(&pack, rule("demo", "other()", "pass")).unwrap();
    run(root, &scan, 0);
    refuse();
    fs::write(&pack, rule("demo", "trace()", "pass")).unwrap();
    fs::write(&source, "trace()  # lintpile-ignore[test/demo]\n").unwrap();
    run(root, &scan, 0);
    refuse();
    fs::write(&source, "pass\n").unwrap();
    fs::rename(root.join("other.py"), root.join("substitute.py")).unwrap();
    run(root, &scan, 0);
    refuse();
    fs::rename(root.join("substitute.py"), root.join("other.py")).unwrap();
    run(root, &scan, 0);
    let cached = fs::read(&current).unwrap();
    run(
        root,
        &[
            "check",
            "--no-cache",
            "--shadow",
            "--write-baseline",
            "current.json",
        ],
        0,
    );
    assert_eq!(fs::read(&current).unwrap(), cached);
    run(root, &ratchet, 0);
    let result: Value = serde_json::from_slice(&fs::read(&candidate).unwrap()).unwrap();
    assert_eq!(result["version"], 3);
    assert_eq!(result["fingerprints"], serde_json::json!({}));
    run(
        root,
        &["baseline-diff", "next.json", "current.json", "--complete"],
        0,
    );
}

#[test]
fn ambiguous_baseline_cannot_filter_findings_or_authorize_a_ratchet() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\ninclude=['case.py']\n",
    )
    .unwrap();
    fs::write(root.join("case.py"), "breakpoint()\nbreakpoint()\n").unwrap();
    run(
        root,
        &["check", "--shadow", "--write-baseline", "full.json"],
        0,
    );
    let full = fs::read_to_string(root.join("full.json")).unwrap();
    let snapshot: Value = serde_json::from_str(&full).unwrap();
    let counts = snapshot["fingerprints"].as_object().unwrap();
    assert_eq!(counts.len(), 1);
    let key = counts.keys().next().unwrap();
    let member = format!("\"{key}\": 2");
    let escaped = format!("\"\\u{:04x}{}\"", key.as_bytes()[0], &key[1..]);
    let bad = root.join("ambiguous.json");
    for text in [
        full.replace(&member, &format!("\"{key}\": 1, {member}")),
        full.replace(&member, &format!("{member}, {escaped}: 1")),
        full.replace("\"scope\":", r#""scope":"paths","scope":"#),
        full.replace("\"provenance\":", r#""provenance":null,"provenance":"#),
        full.replace("\"fingerprints\":", r#""fingerprints":{},"fingerprints":"#),
        full.replace("\"version\":", r#""version":2,"version":"#),
    ] {
        assert_ne!(text, full);
        fs::write(&bad, &text).unwrap();
        run(root, &["check", "--baseline", "ambiguous.json"], 2);
        run(
            root,
            &["check", "case.py", "--baseline", "ambiguous.json"],
            2,
        );
        for (left, right) in [
            ("ambiguous.json", "full.json"),
            ("full.json", "ambiguous.json"),
        ] {
            run(root, &["baseline-diff", left, right], 2);
            run(
                root,
                &[
                    "baseline-diff",
                    left,
                    right,
                    "--complete",
                    "--write-ratchet",
                    "candidate.json",
                ],
                2,
            );
            assert!(!root.join("candidate.json").exists());
        }
        assert_eq!(fs::read_to_string(&bad).unwrap(), text);
    }
    run(root, &["check", "--baseline", "full.json"], 0);
    assert_eq!(fs::read_to_string(root.join("full.json")).unwrap(), full);
}

#[test]
fn scoped_snapshots_never_prove_full_coverage_even_with_identical_paths() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\ninclude=['case.py']\n",
    )
    .unwrap();
    fs::write(root.join("case.py"), "pass\n").unwrap();
    git(&["add", "case.py", "lintpile.toml"]);
    run(root, &["check", "--write-baseline", "full.json"], 0);
    let read = |file: &str| {
        serde_json::from_slice::<Value>(&fs::read(root.join(file)).expect("snapshot"))
            .expect("baseline JSON")
    };
    let full = read("full.json");
    for path in ["case.py", "--staged", "--changed"] {
        run(root, &["check", path, "--write-baseline", "part.json"], 0);
        assert_eq!(
            read("part.json")["provenance"]["inventory"],
            full["provenance"]["inventory"]
        );
        for (left, right) in [("part.json", "full.json"), ("full.json", "part.json")] {
            run(
                root,
                &[
                    "baseline-diff",
                    left,
                    right,
                    "--complete",
                    "--write-ratchet",
                    "candidate.json",
                ],
                2,
            );
            assert!(!root.join("candidate.json").exists());
        }
    }
}

#[test]
fn telemetry_cannot_share_a_report_or_baseline_destination() {
    let dir = project();
    let root = dir.path();
    let cwd = root.join("Source");
    fs::create_dir(&cwd).unwrap();
    fs::write(cwd.join("hero.txt"), "hero").unwrap();
    let config = root.join("lintpile.toml");
    let configure = |enabled, sink: &str| {
        fs::write(
            &config,
            format!("[telemetry]\nenabled={enabled}\njsonl_path='{sink}'\n"),
        )
        .unwrap();
    };
    let args = [
        "check",
        "hero.txt",
        "--no-cache",
        "--format",
        "json",
        "--shadow",
        "--output",
        "report.json",
        "--write-baseline",
        "new.json",
    ];
    let report = cwd.join("report.json");
    let baseline = cwd.join("new.json");
    let reject = |sink: &str, role: &str| {
        configure(true, sink);
        let result = command(&cwd).args(args).output().unwrap();
        let error = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(2), "{sink}: {error}");
        assert!(
            error.contains("telemetry") && error.contains(role),
            "{error}"
        );
        assert!(!error.contains("Wrote baseline"));
    };
    reject("./new.json", "baseline");
    #[cfg(windows)]
    for alias in ["REPORT.json", "report.json::$DATA", "REPORT~1.JSO"] {
        reject(alias, "--output");
    }
    reject("../Source/report.json", "--output");
    assert!(!report.exists() && !baseline.exists());
    fs::write(&report, "old report").unwrap();
    fs::write(&baseline, "old baseline").unwrap();
    fs::hard_link(&report, cwd.join("metrics.jsonl")).unwrap();
    reject("metrics.jsonl", "--output");
    assert_eq!(fs::read(&report).unwrap(), b"old report");
    assert_eq!(fs::read(&baseline).unwrap(), b"old baseline");
    configure(false, "metrics.jsonl");
    run(&cwd, &args, 0);
    configure(true, "events.jsonl");
    for _ in 0..2 {
        run(&cwd, &args, 0);
    }
    let lines = fs::read_to_string(cwd.join("events.jsonl")).unwrap();
    assert_eq!(lines.lines().count(), 2);
    for line in lines.lines() {
        assert_eq!(
            serde_json::from_str::<Value>(line).unwrap()["files_scanned"],
            1
        );
    }
    let saved: Value = serde_json::from_slice(&fs::read(baseline).unwrap()).unwrap();
    assert_eq!(saved["fingerprints"].as_object().unwrap().len(), 1);
    let output: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
    assert_eq!(output["diagnostics"][0]["rule_id"], "files/final-newline");
}

#[test]
fn staged_telemetry_preserves_the_working_baseline_and_index() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let config = root.join("lintpile.toml");
    let policy = "[workspace]\ninclude=['*.txt']\nbaseline='known.json'\n";
    let baseline = root.join("known.json");
    let valid = r#"{"version":1,"fingerprints":[]}"#;
    fs::write(&baseline, valid).unwrap();
    fs::write(root.join("hero.txt"), "hero\n").unwrap();
    fs::write(
        &config,
        format!("{policy}[telemetry]\nenabled=true\njsonl_path='events.jsonl'\n"),
    )
    .unwrap();
    git(&["add", "lintpile.toml", "hero.txt", "known.json"]);
    fs::write(&config, policy).unwrap();
    let working = format!("{valid}  \n");
    fs::write(&baseline, &working).unwrap();
    fs::hard_link(&baseline, root.join("events.jsonl")).unwrap();
    let index = root.join(".git/index");
    let before = fs::read(&index).unwrap();
    for _ in 0..2 {
        let result = command(root)
            .args(["check", "--no-cache", "--staged"])
            .output()
            .unwrap();
        let error = String::from_utf8(result.stderr).unwrap();
        assert_eq!(fs::read(&baseline).unwrap(), working.as_bytes());
        assert_eq!(fs::read(&index).unwrap(), before);
        assert_eq!(fs::read(&config).unwrap(), policy.as_bytes());
        assert_eq!(result.status.code(), Some(2), "{error}");
        assert!(
            error.contains("telemetry") && error.contains("baseline"),
            "{error}"
        );
    }
    run(root, &["check", "--no-cache"], 0);
}

#[test]
fn fix_checks_telemetry_against_the_active_baseline_only_when_writing() {
    let dir = project();
    let root = dir.path();
    let baseline = root.join("approved.json");
    let approved = br#"{"version":1,"fingerprints":[]}"#;
    fs::write(&baseline, approved).unwrap();
    fs::write(
        root.join("lintpile.toml"),
        concat!(
            "[workspace]\nbaseline='approved.json'\n",
            "[telemetry]\nenabled=true\njsonl_path='./approved.json'\n"
        ),
    )
    .unwrap();
    let source = root.join("hero.txt");
    fs::write(&source, "hero").unwrap();
    for flag in ["--diff", "--dry-run"] {
        run(root, &["fix", flag, "--unsafe-fixes", "hero.txt"], 0);
    }
    let result = command(root)
        .args(["fix", "--unsafe-fixes", "hero.txt"])
        .output()
        .unwrap();
    let error = String::from_utf8(result.stderr).unwrap();
    assert_eq!(result.status.code(), Some(2), "{error}");
    assert!(
        error.contains("telemetry") && error.contains("baseline"),
        "{error}"
    );
    assert_eq!(fs::read(&baseline).unwrap(), approved);
    assert_eq!(fs::read(&source).unwrap(), b"hero");
}

#[test]
fn check_writers_preserve_loaded_policy_even_outside_the_selection() {
    let dir = project();
    let root = dir.path();
    let child = root.join("lintpile.toml");
    let parent = root.join("base.toml");
    let config = "extends=['middle.toml']\n[workspace]\ninclude=['*.txt']\n[telemetry]\nenabled=true\njsonl_path='events.jsonl'\n";
    fs::write(&child, config).unwrap();
    fs::write(root.join("middle.toml"), "extends=['./base.toml']\n").unwrap();
    let original = b"# private sentinel\n";
    fs::write(&parent, original).unwrap();
    fs::hard_link(&parent, root.join("alias.json")).unwrap();
    fs::write(root.join("hero.txt"), "hero\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(".", root.join("linked")).unwrap();
    for (report, baseline, role) in [
        #[cfg(unix)]
        ("linked/base.toml", "new.json", "--output"),
        #[cfg(windows)]
        ("BASE.TOML", "new.json", "--output"),
        ("./lintpile.toml", "new.json", "--output"),
        ("alias.json", "new.json", "--output"),
        ("report.json", "alias.json", "--write-baseline"),
    ] {
        let result = command(root)
            .args([
                "check",
                "--output",
                report,
                "--write-baseline",
                baseline,
                "hero.txt",
            ])
            .output()
            .unwrap();
        let error = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(2), "{error}");
        assert!(error.contains(role) && error.contains("config"), "{error}");
        assert!(!error.contains("private sentinel"));
        assert_eq!(fs::read(&child).unwrap(), config.as_bytes());
        assert_eq!(fs::read(&parent).unwrap(), original);
        for absent in ["new.json", "report.json", "events.jsonl"] {
            assert!(!root.join(absent).exists());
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
                "report.json",
                "--write-baseline",
                "new.json",
                "hero.txt",
            ],
            0,
        );
    }
    let read =
        |name: &str| serde_json::from_slice::<Value>(&fs::read(root.join(name)).unwrap()).unwrap();
    assert_eq!(read("report.json")["metrics"]["files_scanned"], 1);
    assert_eq!(read("new.json")["fingerprints"], serde_json::json!({}));
    assert_eq!(
        fs::read_to_string(root.join("events.jsonl"))
            .unwrap()
            .lines()
            .count(),
        2
    );
}

#[test]
fn telemetry_protects_staged_parent_policy_and_refuses_before_edits() {
    let dir = project();
    let git = init_git(dir.path());
    let game = dir.path().join("Game");
    fs::create_dir(&game).unwrap();
    let root = game.as_path();
    let config = root.join("lintpile.toml");
    let parent = dir.path().join("policy.toml");
    let source = root.join("hero.txt");
    let policy = "extends=['../policy.toml']\n[workspace]\ninclude=['*.txt']\n";
    let active = format!("{policy}[telemetry]\nenabled=true\njsonl_path='metrics.log'\n");
    fs::write(&config, &active).unwrap();
    fs::write(&parent, "# staged\n").unwrap();
    fs::write(&source, "hero").unwrap();
    git(&["add", "Game/lintpile.toml", "policy.toml", "Game/hero.txt"]);
    let index = dir.path().join(".git/index");
    let before = fs::read(&index).unwrap();
    fs::write(&parent, "# working\n").unwrap();
    fs::hard_link(&parent, root.join("metrics.log")).unwrap();
    fs::write(&config, policy).unwrap();
    for args in [
        ["check", "--staged", "--no-cache"],
        ["fix", "--unsafe-fixes", "hero.txt"],
    ] {
        if args[0] == "fix" {
            fs::write(&config, &active).unwrap();
            run(root, &["fix", "--dry-run", "hero.txt"], 0);
        }
        let result = command(root).args(args).output().unwrap();
        let error = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(2), "{error}");
        assert!(
            error.contains("telemetry") && error.contains("config"),
            "{error}"
        );
        assert_eq!(fs::read(&parent).unwrap(), b"# working\n");
        assert_eq!(fs::read(&source).unwrap(), b"hero");
        assert_eq!(fs::read(&index).unwrap(), before);
    }
}
