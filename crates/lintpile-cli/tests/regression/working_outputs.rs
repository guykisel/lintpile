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
