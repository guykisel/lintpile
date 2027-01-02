use super::{fs, project, run, run_json, Value};

#[test]
fn exact_text_names_require_readable_bytes_even_without_yaml_rules() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\n[linters.yaml]\nenabled=false\n",
    )
    .unwrap();
    let scan = |path: &str, bytes: &[u8], expected: i32| {
        fs::write(root.join(path), bytes).unwrap();
        let report = run_json(
            root,
            &[
                "check",
                "--no-cache",
                "--format",
                "json",
                "--require-source",
                path,
            ],
            expected,
        );
        assert_eq!(report["metrics"]["files_scanned"], 1);
        assert_eq!(
            report["metrics"]["source_coverage"]["binary"], expected,
            "{path}"
        );
        assert_eq!(report["diagnostics"], serde_json::json!([]));
    };
    for path in ["Dockerfile", "Makefile", "Cargo.lock", ".editorconfig"] {
        scan(path, b"\0binary", 1);
        scan(path, b"# text\n", 0);
    }
    for path in [
        "Dockerfile.bin",
        "Cargo.lock.bak",
        "scene.asset",
        "scene.plist",
    ] {
        scan(path, b"\0binary", 0);
    }
}

#[test]
fn oversized_source_has_independent_coverage_findings_and_policy() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\ncache_dir='.cache'\nmax_text_read_bytes=13\n[policy]\nfail_on_categories=[]\n",
    )
    .unwrap();
    fs::write(root.join("skip.py"), "#\nbreakpoint()\n").unwrap();
    fs::write(root.join("ok.png"), [0; 30]).unwrap();
    fs::write(root.join("exact.py"), "breakpoint()\n").unwrap();
    let agent = |args: &[&str], code| {
        let mut command = vec!["check", "--format", "agent"];
        command.extend_from_slice(args);
        run_json(root, &command, code)
    };
    let report = agent(&["skip.py"], 0);
    assert_eq!(report["schema_version"], "lintpile.agent.v2");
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
    fs::write(
        root.join("script"),
        "#!/usr/bin/env python3\nbreakpoint()\n",
    )
    .unwrap();
    let script = agent(&["script", "--require-source"], 1);
    assert_eq!(script["summary"]["status"], "incomplete");
    run(
        root,
        &["check", "script", "--write-baseline", "approved.json"],
        2,
    );
    assert_eq!(fs::read_to_string(&baseline).unwrap(), "original");
    run(
        root,
        &["check", "skip.py", "--write-baseline", "approved.json"],
        2,
    );
    assert_eq!(fs::read_to_string(baseline).unwrap(), "original");
}

#[test]
fn unavailable_source_blocks_strict_checks_and_preserves_baselines() {
    let dir = project();
    let root = dir.path();
    let source = root.join("case.py");
    let binary = b"breakpoint()\n#\0\n";
    fs::write(&source, binary).unwrap();
    fs::write(root.join("asset.png"), binary).unwrap();
    fs::write(root.join("invalid.py"), b"#\xff\n").unwrap();
    let agent = |args: &[&str], code| {
        let mut command = vec!["check", "--format", "agent"];
        command.extend_from_slice(args);
        run_json(root, &command, code)
    };
    let advisory = agent(&["case.py"], 0);
    assert_eq!(advisory["summary"]["status"], "incomplete");
    assert_eq!(advisory["summary"]["enforcement"], "pass");
    assert_eq!(advisory["findings"], serde_json::json!([]));
    let strict = agent(&["case.py", "--require-source"], 1);
    assert_eq!(strict["summary"]["enforcement"], "block");
    let asset = agent(&["asset.png", "--require-source"], 0);
    assert_eq!(asset["summary"]["status"], "clean");
    let full = agent(&["--require-source", "--shadow", "--no-cache"], 0);
    assert_eq!(full["summary"]["enforcement"], "shadow");
    let coverage = &full["summary"]["source_coverage"];
    assert_eq!(coverage["binary"], 1);
    assert_eq!(coverage["invalid_utf8"], 1);
    assert_eq!(coverage["over_limit"], 0);
    let baseline = root.join("approved.json");
    fs::write(&baseline, "original").unwrap();
    for name in ["case.py", "invalid.py"] {
        run(
            root,
            &[
                "check",
                name,
                "--shadow",
                "--write-baseline",
                "approved.json",
            ],
            2,
        );
        assert_eq!(fs::read(&baseline).unwrap(), b"original");
    }
    assert_eq!(fs::read(&source).unwrap(), binary);
    fs::write(&source, "pass\n").unwrap();
    let restored = agent(&["case.py", "--require-source"], 0);
    assert_eq!(restored["summary"]["status"], "clean");
}

#[test]
fn all_formats_report_source_gaps_on_warm_and_uncached_checks() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\ncache_dir='.cache'\nmax_text_read_bytes=12\n",
    )
    .unwrap();
    fs::write(root.join("test.py"), "breakpoint()\n").unwrap();
    fs::write(root.join("binary.py"), b"#\0\n").unwrap();
    fs::write(root.join("invalid.py"), b"#\xff\n").unwrap();
    for format in ["human", "github", "json", "sarif", "agent"] {
        for cached in [false, true] {
            let mut args = vec![
                "check",
                "test.py",
                "binary.py",
                "invalid.py",
                "--require-source",
                "--format",
                format,
            ];
            if !cached {
                args.push("--no-cache");
            }
            let report = run(root, &args, 1);
            if matches!(format, "human" | "github") {
                assert!(report.contains("Incomplete source coverage"));
                assert!(report.contains("1 source file(s) classified as binary"));
                assert!(report.contains("1 source file(s) contain invalid UTF-8"));
                assert!(!report.contains("no issues found"));
                continue;
            }
            let parsed: Value = serde_json::from_str(&report).unwrap();
            let summary = match format {
                "agent" => &parsed["summary"],
                "sarif" => &parsed["runs"][0]["properties"],
                _ => {
                    assert_eq!(parsed["metrics"]["cache_hits"], 3 * usize::from(cached));
                    &parsed["metrics"]
                }
            };
            assert_eq!(summary["source_coverage"]["over_limit"], 1, "{format}");
            assert_eq!(summary["source_coverage"]["binary"], 1, "{format}");
            assert_eq!(summary["source_coverage"]["invalid_utf8"], 1, "{format}");
            assert_eq!(summary["source_coverage"]["max_text_read_bytes"], 12);
            assert_eq!(summary["enforcement"], "block");
        }
    }
}

#[test]
fn long_dependency_paths_do_not_hide_included_python_sources() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nexclude = ['**/node_modules/**']\n",
    )
    .unwrap();
    // Cross the traditional Windows MAX_PATH without a long individual component.
    let deep = "nested_segment/".repeat(20);
    let included = format!("app/src/{deep}probe.py");
    let excluded = format!("app/node_modules/{deep}probe.py");
    let source = b"breakpoint()\n";
    for relative in ["near.py", &included, &excluded] {
        let file = root.join(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, source).unwrap();
    }
    let report = run(
        root,
        &["check", "--shadow", "--no-cache", "--format", "json"],
        0,
    );
    let json: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(json["metrics"]["files_scanned"], 3, "{report}"); // includes config
    let mut calls: Vec<_> = json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["rule_id"] == "smells/python-breakpoint")
        .map(|d| d["location"]["path"].as_str().unwrap().replace('\\', "/"))
        .collect();
    calls.sort();
    assert_eq!(calls, [included, "near.py".to_owned()]);
    assert_eq!(fs::read(root.join(excluded)).unwrap(), source);
    dir.close().unwrap();
}

#[cfg(feature = "arch")]
const GRAPH_LIMIT: usize = 1100;

#[cfg(feature = "arch")]
const EDGE: &str = "{\"name\":\"B\",\"references\":[\"A\"]}\n";

#[cfg(all(feature = "arch", any(unix, windows)))]
#[test]
fn required_graph_links_are_unavailable_in_selected_and_companion_scopes() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file as symlink;

    let dir = project();
    let root = dir.path();
    let config = "[workspace]\nvcs='none'\ncache_dir='.cache'\ninclude=['*.asmdef','*.png']\n";
    fs::write(root.join("lintpile.toml"), config).unwrap();
    fs::write(
        root.join("A.asmdef"),
        "{\"name\":\"A\",\"references\":[\"B\"]}\n",
    )
    .unwrap();
    fs::write(root.join("target"), EDGE).unwrap();
    let b = root.join("B.asmdef");
    if let Err(error) = symlink("target", &b) {
        #[cfg(windows)]
        if error.raw_os_error() == Some(1314) {
            eprintln!("Skipping symlink test: {error}");
            return;
        }
        panic!("creating symlink: {error}");
    }
    symlink("target", root.join("sprite.png")).unwrap();
    let agent = |extra: &[&str], code| {
        let mut args = vec!["check", "--format", "agent", "--require-source"];
        args.extend_from_slice(extra);
        run_json(root, &args, code)
    };
    for (args, files) in [
        (&["--no-cache"][..], 3),
        (&[][..], 3),
        (&[][..], 3),
        (&["A.asmdef"][..], 1),
        (&["B.asmdef"][..], 1),
    ] {
        let report = agent(args, 1);
        let summary = &report["summary"];
        assert_eq!(summary["status"], "incomplete");
        assert_eq!(summary["files_scanned"], files);
        assert_eq!(summary["source_coverage"]["symlink"], 1);
        assert_eq!(report["findings"], serde_json::json!([]));
    }
    let human = run(root, &["check", "--format", "human"], 0);
    assert!(
        human.contains("required graph source(s) are symlinks"),
        "{human}"
    );
    assert_eq!(agent(&["sprite.png"], 0)["summary"]["status"], "clean");
    let shadow = agent(&["--shadow"], 0);
    assert_eq!(shadow["summary"]["status"], "incomplete");
    assert_eq!(shadow["summary"]["enforcement"], "shadow");
    let baseline = root.join("approved.json");
    let write = ["check", "--shadow", "--write-baseline", "approved.json"];
    run(root, &write, 2);
    assert!(!baseline.exists());
    run(
        root,
        &["check", "A.asmdef", "--write-baseline", "approved.json"],
        2,
    );
    assert!(!baseline.exists());
    fs::write(&baseline, "keep").unwrap();
    run(root, &write, 2);
    assert_eq!(fs::read(&baseline).unwrap(), b"keep");
    fs::write(
        root.join("lintpile.toml"),
        format!("{config}[linters.arch]\nenabled=false\n"),
    )
    .unwrap();
    assert_eq!(agent(&[], 0)["summary"]["status"], "clean");
    fs::write(root.join("lintpile.toml"), config).unwrap();
    fs::remove_file(&b).unwrap();
    fs::write(&b, EDGE).unwrap();
    assert_eq!(
        agent(&[], 1)["findings"][0]["rule_id"],
        "arch/no-circular-dependencies"
    );
    fs::write(&b, "{\"name\":\"B\"}\n").unwrap();
    assert_eq!(agent(&[], 0)["summary"]["status"], "clean");
    run(root, &write, 0);
    assert_ne!(fs::read(&baseline).unwrap(), b"keep");
}

#[cfg(feature = "arch")]
#[test]
fn graph_only_manifest_budget_tracks_the_selected_snapshot() {
    graph_only_manifest(
        format!("{EDGE:>width$}", width = GRAPH_LIMIT + 1).as_bytes(),
        "over_limit",
    );
}

#[cfg(feature = "arch")]
#[test]
fn graph_only_binary_manifest_tracks_the_selected_snapshot() {
    graph_only_manifest(b"#\0\n", "binary");
}

#[cfg(feature = "arch")]
#[test]
fn graph_only_late_nul_tracks_the_selected_snapshot() {
    let mut bytes = format!("{EDGE:>GRAPH_LIMIT$}").into_bytes();
    bytes[1024] = 0;
    graph_only_manifest(&bytes, "binary");
}

#[test]
fn late_nul_does_not_hide_file_only_findings() {
    let dir = project();
    let root = dir.path();
    let text = format!("breakpoint()\n#{}\0\n", " ".repeat(1024));
    fs::write(root.join("check.py"), text).unwrap();
    for hits in [0, 1] {
        let report = run_json(
            root,
            &["check", "check.py", "--format", "json", "--shadow"],
            0,
        );
        assert_eq!(report["metrics"]["cache_hits"], hits);
        assert_eq!(report["metrics"]["source_coverage"]["binary"], 0);
        assert_eq!(report["metrics"]["files_skipped_binary"], 0);
        assert!(report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["rule_id"] == "smells/python-breakpoint"));
    }
}

#[cfg(feature = "arch")]
#[test]
fn graph_only_duplicate_references_track_the_selected_snapshot() {
    graph_only_manifest(
        br#"{"name":"B","references":["A"],"\u0072eferences":[]}"#,
        "partial_inventories",
    );
}

#[cfg(feature = "arch")]
#[test]
fn graph_only_invalid_manifest_tracks_the_selected_snapshot() {
    graph_only_manifest(b"#\xff\n", "invalid_utf8");
}

#[cfg(feature = "arch")]
fn graph_only_manifest(unavailable: &[u8], reason: &str) {
    // Isolate coverage from files/utf8-encoding when B is selected directly.
    let config = format!("[workspace]\ncache_dir='.cache'\nmax_text_read_bytes={GRAPH_LIMIT}\ninclude=['*.asmdef']\n\
                  [linters.files]\nenabled=false\n[linters.arch]\nenabled=true\n");
    let repo = super::TestRepo::new(&[
        ("lintpile.toml", config.as_bytes()),
        ("A.asmdef", b"{\"name\":\"A\"}\n"),
        ("B.asmdef", unavailable),
    ]);
    let root = repo.root();
    let a = root.join("A.asmdef");
    let b = root.join("B.asmdef");
    repo.git(&["add", "."]);
    repo.commit_fixture("fixture");
    fs::write(&a, "{\"name\":\"A\",\"references\":[\"B\"]}\n").expect("stage edge from A");
    repo.git(&["add", "A.asmdef"]);
    let report = |args: &[&str], code| {
        let mut cmd = vec!["check", "--format", "agent"];
        cmd.extend_from_slice(args);
        run_json(root, &cmd, code)
    };
    let incomplete = |out: Value, files| {
        assert_eq!(out["summary"]["status"], "incomplete", "{out}");
        for key in ["over_limit", "binary", "invalid_utf8"] {
            assert_eq!(
                out["summary"]["source_coverage"][key],
                usize::from(key == reason),
                "{out}"
            );
        }
        assert_eq!(out["summary"]["files_scanned"], files);
        assert_eq!(out["findings"], serde_json::json!([]));
    };
    incomplete(report(&[], 0), 2);
    let warm = run_json(root, &["check", "--format", "json"], 0);
    assert_eq!(warm["metrics"]["cache_hits"], 2);
    assert_eq!(warm["metrics"]["source_coverage"][reason], 1);
    incomplete(report(&["A.asmdef", "--no-cache"], 0), 1);
    incomplete(report(&["--changed"], 0), 1);
    incomplete(report(&["A.asmdef"], 0), 1);
    incomplete(report(&["A.asmdef", "--require-source"], 1), 1);
    incomplete(report(&["B.asmdef", "--require-source"], 1), 1);
    let baseline = root.join("approved.json");
    fs::write(&baseline, "original").expect("seed baseline");
    run(
        root,
        &["check", "A.asmdef", "--write-baseline", "approved.json"],
        2,
    );
    assert_eq!(
        fs::read(&baseline).expect("read preserved baseline"),
        b"original"
    );
    let cycle = format!("{EDGE:>GRAPH_LIMIT$}");
    fs::write(&b, &cycle).expect("complete cycle");
    let exact = report(&["A.asmdef", "--require-source"], 1);
    assert_eq!(exact["summary"]["status"], "violations");
    assert_eq!(
        exact["findings"][0]["rule_id"],
        "arch/no-circular-dependencies"
    );
    assert_eq!(report(&["--no-cache"], 1)["findings"], exact["findings"]);
    fs::write(&b, "{\"name\":\"B\"}\n").expect("break cycle");
    assert_eq!(report(&["A.asmdef"], 0)["summary"]["status"], "clean");
    incomplete(report(&["--staged", "--require-source"], 1), 1);
    fs::write(&b, &cycle).expect("restore cycle");
    assert_eq!(report(&["A.asmdef"], 1)["findings"], exact["findings"]);
    fs::write(&b, unavailable).expect("restore unavailable B");
    incomplete(report(&["A.asmdef"], 0), 1);
    fs::write(
        root.join("lintpile.toml"),
        config.replace("enabled=true", "enabled=false"),
    )
    .expect("disable architecture checks");
    assert_eq!(
        report(&["A.asmdef", "--require-source"], 0)["summary"]["status"],
        "clean"
    );
}

#[test]
fn powershell_comment_inputs_require_source_without_file_checks() {
    let dir = project();
    let root = dir.path();
    let config = "[workspace]\nvcs='none'\ninclude=['Cook.*']\nmax_text_read_bytes=64\n[linters.files]\nenabled=false\n";
    fs::write(root.join("lintpile.toml"), config).unwrap();
    fs::write(root.join("Cook.ps1"), [b'x'; 65]).unwrap();
    fs::write(root.join("Cook.PsM1"), b"# ... existing code ...\n#\0\n").unwrap();
    fs::write(root.join("Cook.psd1"), b"#\xff\n").unwrap();
    fs::write(root.join("Cook.psm1.bak"), [0; 65]).unwrap();
    let check = |code| {
        let output = run(
            root,
            &["check", "--require-source", "--format", "agent"],
            code,
        );
        serde_json::from_str::<Value>(&output).unwrap()
    };
    let report = check(1);
    let coverage = &report["summary"]["source_coverage"];
    for reason in ["binary", "invalid_utf8", "over_limit"] {
        assert_eq!(coverage[reason], 1, "{reason}");
    }
    assert_eq!(report["summary"]["status"], "incomplete");
    assert_eq!(report["findings"], serde_json::json!([]));
    let baseline = root.join("approved.json");
    fs::write(&baseline, "reviewed").unwrap();
    run(
        root,
        &[
            "check",
            "Cook.PsM1",
            "--shadow",
            "--write-baseline",
            "approved.json",
        ],
        2,
    );
    assert_eq!(fs::read(&baseline).unwrap(), b"reviewed");

    fs::write(
        root.join("lintpile.toml"),
        format!("{config}[linters.yaml]\nenabled=false\n"),
    )
    .unwrap();
    assert_eq!(check(0)["summary"]["status"], "clean");
}

#[test]
fn unreadable_defold_scripts_count_only_for_declared_projects() {
    let dir = project();
    let root = dir.path();
    for file in [
        "hero.script",
        "menu.gui_script",
        "world.render_script",
        "other.script.data",
    ] {
        fs::write(root.join(file), b"--\xff\n").unwrap();
    }
    for (config, expected) in [("", 0), ("[targets]\ndefold='1'\n", 3)] {
        fs::write(root.join("lintpile.toml"), config).unwrap();
        let report = run_json(
            root,
            &["check", "--shadow", "--format", "json", "--require-source"],
            0,
        );
        assert_eq!(
            report["metrics"]["source_coverage"]["invalid_utf8"],
            expected
        );
    }
}

#[test]
fn windowed_python_gaps_protect_the_baseline_with_either_source_pack() {
    for disabled in ["files", "yaml"] {
        let dir = project();
        let root = dir.path();
        fs::write(
            root.join("lintpile.toml"),
            format!("[workspace]\nvcs='none'\n[linters.{disabled}]\nenabled=false\n"),
        )
        .unwrap();
        let path = "export.PyW";
        fs::write(root.join(path), b"\xff\n").unwrap();
        let report = run_json(
            root,
            &[
                "check",
                "--no-cache",
                "--format",
                "json",
                "--require-source",
                path,
            ],
            1,
        );
        assert_eq!(
            report["metrics"]["source_coverage"]["invalid_utf8"], 1,
            "{disabled}"
        );
        let baseline = root.join("approved.json");
        fs::write(&baseline, b"previous").unwrap();
        run(
            root,
            &["check", path, "--write-baseline", "approved.json"],
            2,
        );
        assert_eq!(fs::read(baseline).unwrap(), b"previous");
    }
}
