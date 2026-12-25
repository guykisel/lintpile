use super::{fs, init_git, project, rule, run, Value};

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
    run(root, &["baseline-diff", "next.json", "v1.json"], 0);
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
