//! A rule definition is a policy input, even when it produces no findings.
use super::{command, fs, project, rule, run, run_json, TestRepo};

#[test]
fn loaded_layers_survive_output_aliases_even_when_overridden() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("rules")).unwrap();
    let early = rule("local", "other()", "pass");
    let late = rule("local", "trace()", "pass");
    let first = root.join("rules/early.yaml");
    let last = root.join("late.YML");
    fs::write(&first, &early).unwrap();
    fs::write(&last, &late).unwrap();
    fs::hard_link(&first, root.join("alias.log")).unwrap();
    fs::write(root.join("case.py"), "trace()\n").unwrap();
    let report = root.join("prior.log");
    fs::write(&report, "previous").unwrap();
    let configure = |sink| {
        let cfg = format!("[workspace]\nvcs='none'\ninclude=['*.py']\ncache_dir='.cache'\n[linters.yaml]\nrule_dirs=['./rules','late.YML']\n[telemetry]\nenabled=true\njsonl_path='{sink}'\n");
        fs::write(root.join("lintpile.toml"), &cfg).unwrap();
        cfg
    };
    for (sink, args) in [
        (
            "events.log",
            vec![
                "check",
                "case.py",
                "--output",
                "./late.YML",
                "--write-baseline",
                "new.log",
            ],
        ),
        (
            "events.log",
            vec![
                "check",
                "case.py",
                "--output",
                "prior.log",
                "--write-baseline",
                "alias.log",
            ],
        ),
        (
            "alias.log",
            vec!["check", "case.py", "--output", "prior.log"],
        ),
        ("late.YML", vec!["fix", "case.py", "--unsafe-fixes"]),
    ] {
        let policy = configure(sink);
        let output = command(root).args(args).output().unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(2), "{error}");
        assert!(
            error.contains("rule") && (error.contains("early.yaml") || error.contains("late.YML")),
            "{error}"
        );
        assert!(!error.contains("trace()"));
        assert_eq!(fs::read_to_string(&first).unwrap(), early);
        assert_eq!(fs::read_to_string(&last).unwrap(), late);
        assert_eq!(fs::read(root.join("case.py")).unwrap(), b"trace()\n");
        assert_eq!(fs::read(&report).unwrap(), b"previous");
        assert_eq!(
            fs::read_to_string(root.join("lintpile.toml")).unwrap(),
            policy
        );
        assert!(!root.join("new.log").exists());
        assert!(!root.join("events.log").exists());
    }
    configure("events.log");
    for _ in 0..2 {
        let result = run_json(
            root,
            &["check", "case.py", "--shadow", "--format", "json"],
            0,
        );
        assert_eq!(result["diagnostics"][0]["rule_id"], "test/local");
    }
    run(root, &["fix", "case.py", "--unsafe-fixes"], 0);
    assert_eq!(fs::read(root.join("case.py")).unwrap(), b"pass\n");
    assert_eq!(fs::read_to_string(&last).unwrap(), late);
}

#[test]
fn staged_rules_protect_their_working_paths_not_the_extract() {
    let yaml = rule("local", "trace()", "pass");
    let name = "game/rules/local.yaml";
    let repo = TestRepo::new(&[
        (
            "game/lintpile.toml",
            b"[workspace]\nvcs='git'\ninclude=['*.py']\n".as_slice(),
        ),
        (name, yaml.as_bytes()),
        ("game/case.py", b"pass\n"),
    ]);
    repo.git(&["add", "game"]);
    repo.commit_fixture("base");
    repo.write_files(&[("game/case.py", b"trace()\n".as_slice())]);
    repo.git(&["add", "game/case.py"]);
    repo.write_files(&[(name, b"unstaged: [".as_slice())]);
    let root = repo.root().join("game");
    let index = repo.root().join(".git/index");
    let before = fs::read(&index).unwrap();
    let args = ["check", "--staged", "--shadow", "--format", "json"];
    for exists in [true, false] {
        let result = run_json(&root, &args, 0);
        assert_eq!(result["diagnostics"][0]["rule_id"], "test/local");
        let output = command(&root)
            .args(args)
            .args(["--output", "rules/local.yaml"])
            .output()
            .unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(2), "{error}");
        assert!(error.contains("local.yaml"), "{error}");
        assert_eq!(fs::read(&index).unwrap(), before);
        let path = repo.root().join(name);
        if exists {
            assert_eq!(fs::read(&path).unwrap(), b"unstaged: [");
            fs::remove_file(path).unwrap();
        } else {
            assert!(!path.exists());
        }
    }
}

#[test]
fn disabled_layers_are_not_policy_inputs() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[linters.yaml]\nenabled=false\nrule_dirs=['unused.yaml']\n",
    )
    .unwrap();
    fs::write(root.join("unused.yaml"), "not a rule").unwrap();
    fs::write(root.join("case.py"), "pass\n").unwrap();
    run(
        root,
        &[
            "check",
            "case.py",
            "--output",
            "unused.yaml",
            "--format",
            "json",
        ],
        0,
    );
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("unused.yaml")).unwrap()).unwrap();
    assert_eq!(saved["metrics"]["files_scanned"], 1);
}

#[cfg(unix)]
#[test]
fn policy_paths_do_not_round_trip_through_display_names() {
    use std::os::unix::ffi::OsStrExt;
    let dir = project();
    let root = dir.path();
    let rules = root.join("rules");
    fs::create_dir(&rules).unwrap();
    fs::write(root.join("case.py"), "pass\n").unwrap();
    let literal = rules.join(r"nested\local.yaml");
    let yaml = rule("literal", "trace()", "pass");
    fs::write(&literal, &yaml).unwrap();
    run(
        root,
        &["check", "case.py", "--output", r"rules/nested\local.yaml"],
        2,
    );
    assert_eq!(fs::read_to_string(&literal).unwrap(), yaml);
    let raw = rules.join(std::ffi::OsStr::from_bytes(b"raw-\xff.yml"));
    fs::rename(literal, &raw).unwrap();
    fs::hard_link(&raw, root.join("alias.log")).unwrap();
    run(root, &["check", "case.py", "--output", "alias.log"], 2);
    assert_eq!(fs::read_to_string(raw).unwrap(), yaml);
    run(root, &["check", "case.py", "--output", "separate.log"], 0);
}
