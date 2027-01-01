use super::{fs, run, run_json, TestRepo, Value};

#[test]
fn staged_outputs_preserve_unstaged_edits_on_clean_and_blocked_checks() {
    let name = "validation.json";
    let committed = b"{\"level\":1}\n";
    let working = b"{\"level\":3,\"unstaged\":true}\n";
    let repo = TestRepo::new(&[
        (
            "lintpile.toml",
            b"[workspace]\nvcs='git'\n[rules]\n'files/final-newline'='error'\n",
        ),
        (name, committed),
    ]);
    let root = repo.root();
    repo.git(&["add", "lintpile.toml", name]);
    repo.commit_fixture("base");
    for (staged, exit) in [(b"{\"level\":2}".as_slice(), 1), (b"{\"level\":2}\n", 0)] {
        repo.write_files(&[(name, staged)]);
        repo.git(&["add", name]);
        repo.write_files(&[(name, working)]);
        let index = fs::read(root.join(".git/index")).unwrap();
        let link = root.join("alias.json");
        fs::hard_link(root.join(name), &link).unwrap();
        let args = ["check", "--staged", "--no-cache", "--format", "json"];
        let stdout = run_json(root, &args, exit);
        let refuse = |role: &str, path: &str| {
            let result = super::command(root)
                .args(args)
                .args([role, path])
                .output()
                .unwrap();
            let error = String::from_utf8(result.stderr).unwrap();
            assert_eq!(fs::read(root.join(name)).unwrap(), working, "{role} {path}");
            assert_eq!(result.status.code(), Some(2), "{error}");
            assert!(
                error.contains(role) && error.contains(name) && error.contains("staged"),
                "{error}"
            );
            assert!(!error.contains("Wrote baseline"));
        };
        for role in ["--output", "--write-baseline"] {
            refuse(role, name);
            refuse(role, "alias.json");
            #[cfg(windows)]
            run(
                root,
                &["check", "--staged", role, "validation.json:stream"],
                2,
            );
            if root.join("VALIDATION.JSON").exists() {
                refuse(role, "VALIDATION.JSON");
            }
        }
        fs::remove_file(link).unwrap();
        repo.write_files(&[("out/validation.json", b"old"), ("base.json", b"old")]);
        run(
            root,
            &[
                args.as_slice(),
                &[
                    "--output",
                    "out/validation.json",
                    "--write-baseline",
                    "base.json",
                ],
            ]
            .concat(),
            exit,
        );
        let read =
            |path| serde_json::from_slice::<Value>(&fs::read(root.join(path)).unwrap()).unwrap();
        assert_eq!(
            read("out/validation.json")["diagnostics"],
            stdout["diagnostics"]
        );
        assert_eq!(
            read("base.json")["fingerprints"].as_object().unwrap().len(),
            usize::from(exit != 0)
        );
        assert_eq!(fs::read(root.join(name)).unwrap(), working);
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
        assert_eq!(repo.git_bytes(&["show", ":validation.json"]), staged);
        assert_eq!(repo.git_bytes(&["show", "HEAD:validation.json"]), committed);
    }
}

#[test]
fn staged_outputs_use_proposed_telemetry_before_any_write() {
    let policy = |sink, enabled| {
        format!(
            "[workspace]\ninclude=['*.txt']\n[telemetry]\nenabled={enabled}\njsonl_path='{sink}'\n"
        )
    };
    let repo = TestRepo::new(&[("hero.txt", b"base\n")]);
    let root = repo.root();
    repo.git(&["add", "hero.txt"]);
    repo.commit_fixture("base");
    repo.write_files(&[("hero.txt", b"staged\n")]);
    repo.git(&["add", "hero.txt"]);
    repo.write_files(&[("hero.txt", b"working\n")]);
    fs::hard_link(root.join("hero.txt"), root.join("alias.jsonl")).unwrap();
    let stage = |sink, enabled| {
        repo.write_files(&[("lintpile.toml", policy(sink, enabled).as_bytes())]);
        repo.git(&["add", "lintpile.toml"]);
        repo.write_files(&[("lintpile.toml", policy("local.jsonl", true).as_bytes())]);
    };
    let check = ["check", "--staged"];
    stage("alias.jsonl", true);
    let output = super::command(root)
        .args(check)
        .args(["--output", "report.json", "--write-baseline", "base.json"])
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(2), "{error}");
    assert!(
        error.contains("telemetry") && error.contains("hero.txt"),
        "{error}"
    );
    for path in ["base.json", "report.json"] {
        assert!(!root.join(path).exists());
    }
    stage("alias.jsonl", false);
    run(root, &check, 0);
    stage("metrics.jsonl", true);
    run(root, &check, 0);
    run(root, &check, 0);
    let lines = fs::read_to_string(root.join("metrics.jsonl")).unwrap();
    assert_eq!(lines.lines().count(), 2);
    assert!(!root.join("local.jsonl").exists());
    assert_eq!(fs::read(root.join("hero.txt")).unwrap(), b"working\n");
    fs::remove_file(root.join("hero.txt")).unwrap();
    run(root, &["check", "--staged", "--output", "hero.txt"], 2);
    assert!(!root.join("hero.txt").exists());
    assert_eq!(
        fs::read_to_string(root.join("metrics.jsonl")).unwrap(),
        lines
    );
}

#[test]
fn staged_outputs_respect_selected_deletions_and_missing_directories() {
    let repo = TestRepo::new(&[("old/file.txt", b"base\n")]);
    let root = repo.root();
    repo.git(&["add", "old/file.txt", "lintpile.toml"]);
    repo.commit_fixture("base");
    repo.git(&["rm", "--cached", "old/file.txt"]);
    let args = ["check", "--staged", "--output"];
    run(root, &[args.as_slice(), &["old/file.txt"]].concat(), 2);
    assert_eq!(fs::read(root.join("old/file.txt")).unwrap(), b"base\n");
    fs::remove_file(root.join("old/file.txt")).unwrap();
    fs::remove_dir(root.join("old")).unwrap();
    run(root, &[args.as_slice(), &["report.json"]].concat(), 0);
    assert!(root.join("report.json").is_file());
}

#[test]
fn staged_writers_preserve_the_active_git_index_in_both_worktree_layouts() {
    for linked in [false, true] {
        let repo = TestRepo::new(&[("hero.py", b"pass\n".as_slice())]);
        repo.git(&["add", "hero.py"]);
        repo.commit_fixture("base");
        let dir = super::project();
        let root = if linked {
            repo.git(&[
                "worktree",
                "add",
                "--detach",
                dir.path().join("linked").to_str().unwrap(),
            ]);
            dir.path().join("linked")
        } else {
            repo.root().to_owned()
        };
        let git = |args: &[&str]| {
            let output = super::fixture_command(&root, "git")
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            output.stdout
        };
        let config = root.join("lintpile.toml");
        let policy = b"[workspace]\nvcs='git'\ninclude=['*.py']\n[telemetry]\nenabled=true\njsonl_path='events.log'\n";
        fs::write(&config, policy).unwrap();
        let source = root.join("hero.py");
        let staged = b"breakpoint()\n";
        fs::write(&source, staged).unwrap();
        git(&["add", "hero.py", "lintpile.toml"]);
        fs::write(&source, b"# working\n").unwrap();
        let index = root.join(
            String::from_utf8(git(&["rev-parse", "--git-path", "index"]))
                .unwrap()
                .trim_end(),
        );
        let before = fs::read(&index).unwrap();
        fs::hard_link(&index, root.join("alias.log")).unwrap();
        fs::write(root.join("prior.log"), "previous").unwrap();
        let check = ["check", "--staged", "--shadow", "--format", "json"];
        for (report, baseline) in [
            ("alias.log", "new.log"),
            ("prior.log", "alias.log"),
            (index.to_str().unwrap(), "new.log"),
        ] {
            let out = super::command(&root)
                .args(check)
                .args(["--output", report, "--write-baseline", baseline])
                .output()
                .unwrap();
            let error = String::from_utf8(out.stderr).unwrap();
            assert_eq!(out.status.code(), Some(2), "{error}");
            assert!(
                error.contains("index") && error.contains("separate"),
                "{error}"
            );
            assert_eq!(fs::read(&index).unwrap(), before);
            assert_eq!(git(&["show", ":hero.py"]), staged);
            assert_eq!(fs::read(&source).unwrap(), b"# working\n");
            assert_eq!(fs::read(&config).unwrap(), policy);
            assert_eq!(fs::read(root.join("prior.log")).unwrap(), b"previous");
            assert!(!root.join("events.log").exists());
            assert!(!root.join("new.log").exists());
        }
        for _ in 0..2 {
            run(
                &root,
                &[
                    "check",
                    "--staged",
                    "--shadow",
                    "--format",
                    "json",
                    "--output",
                    "prior.log",
                    "--write-baseline",
                    "new.log",
                ],
                0,
            );
            let read = |file| {
                serde_json::from_slice::<Value>(&fs::read(root.join(file)).unwrap()).unwrap()
            };
            assert_eq!(
                read("prior.log")["diagnostics"][0]["rule_id"],
                "smells/python-breakpoint"
            );
            assert!(!read("new.log")["fingerprints"]
                .as_object()
                .unwrap()
                .is_empty());
            assert_eq!(fs::read(&index).unwrap(), before);
        }
        assert_eq!(
            fs::read_to_string(root.join("events.log"))
                .unwrap()
                .lines()
                .count(),
            2
        );
    }
}

#[test]
fn redirected_and_split_indexes_are_protected_before_telemetry() {
    let repo = TestRepo::new(&[("hero.py", b"pass\n".as_slice())]);
    let root = repo.root();
    repo.git(&["add", "hero.py"]);
    repo.commit_fixture("base");
    let policy = b"[workspace]\nvcs='git'\ninclude=['*.py']\n[telemetry]\nenabled=true\njsonl_path='alias.log'\n";
    repo.write_files(&[
        ("lintpile.toml", policy.as_slice()),
        ("hero.py", b"# staged\n"),
    ]);
    repo.git(&["add", "hero.py", "lintpile.toml"]);
    repo.git(&["update-index", "--split-index"]);
    let shared = root.join(repo.git(&["rev-parse", "--shared-index-path"]).trim_end());
    let redirected = root.join("alternate index");
    fs::copy(root.join(".git/index"), &redirected).unwrap();
    let active = fs::read(&redirected).unwrap();
    let companion = fs::read(&shared).unwrap();
    for index in [&redirected, &shared] {
        let alias = root.join("alias.log");
        fs::hard_link(index, &alias).unwrap();
        let out = super::command(root)
            .env("GIT_INDEX_FILE", &redirected)
            .args(["check", "--staged", "--output", "new.log"])
            .output()
            .unwrap();
        let error = String::from_utf8(out.stderr).unwrap();
        assert_eq!(out.status.code(), Some(2), "{error}");
        assert!(
            error.contains("index") && error.contains("telemetry"),
            "{error}"
        );
        assert_eq!(fs::read(&redirected).unwrap(), active);
        assert_eq!(fs::read(&shared).unwrap(), companion);
        assert!(!root.join("new.log").exists());
        fs::remove_file(alias).unwrap();
    }
}
