use super::{fs, init_git, project, run, Value};

#[test]
fn check_staged_reads_index_including_snippets() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let name = "partial staged.py";
    let path = root.join(name);
    fs::write(&path, "breakpoint()\n").unwrap();
    git(&["add", "--", name, "lintpile.toml"]);
    fs::write(&path, "pass\n").unwrap();
    let check = || {
        let report = run(root, &["check", "--staged", "--format", "agent"], 1);
        let json: Value = serde_json::from_str(&report).unwrap();
        assert_eq!(json["findings"][0]["snippet"], "breakpoint()");
        assert_eq!(json["findings"][0]["file"], name);
    };
    check();
    run(root, &["fix", "--staged"], 2);
    run(root, &["check", "--staged", name], 2);
    assert_eq!(fs::read_to_string(&path).unwrap(), "pass\n");
    fs::remove_file(path).unwrap();
    check();
}

#[test]
fn staged_case_move_deletion_and_policy_inputs_use_proposed_bytes() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nbaseline = 'baseline.json'\n[policy]\nfail_on_categories = []\n",
    )
    .unwrap();
    fs::write(
        root.join("baseline.json"),
        r#"{"version":1,"fingerprints":[]}"#,
    )
    .unwrap();
    fs::write(root.join("old.py"), "breakpoint()\n").unwrap();
    fs::write(root.join("gone.py"), "breakpoint()\n").unwrap();
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "base",
    ]);
    git(&["mv", "old.py", "tmp.py"]);
    git(&["mv", "tmp.py", "Old.py"]);
    git(&["rm", "gone.py"]);
    fs::write(root.join("rules/local.yaml"), "broken: [").unwrap();
    fs::write(root.join("baseline.json"), "invalid").unwrap();
    let report = run(root, &["check", "--staged", "--format", "agent"], 1);
    let json: Value = serde_json::from_str(&report).unwrap();
    assert_eq!(json["findings"][0]["file"], "Old.py");
    assert_eq!(json["summary"]["files_scanned"], 1);
    git(&["add", "rules/local.yaml"]);
    fs::remove_file(root.join("rules/local.yaml")).unwrap();
    run(root, &["check", "--staged"], 2);
}

#[test]
fn staged_policy_and_extends_ignore_checkout_edits_and_preserve_index() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let policy = root.join("lintpile.toml");
    let parent = root.join("base.toml");
    fs::write(&policy, "extends = ['base.toml']\n").unwrap();
    fs::write(&parent, "[workspace]\ninclude = ['**/*.rs']\n").unwrap();
    fs::write(root.join("case.rs"), "fn main() {}").unwrap();
    git(&["add", "case.rs"]);
    let args = [
        "check",
        "--staged",
        "--no-cache",
        "--fail-on",
        "warning",
        "--format",
        "agent",
    ];
    run(root, &args, 2);
    git(&["add", "lintpile.toml"]);
    run(root, &args, 2);
    git(&["add", "base.toml"]);
    let index = root.join(".git/index");
    let before = fs::read(&index).unwrap();
    let expected = run(root, &args, 1);
    assert!(expected.contains("files/final-newline"));
    let excluded = "[workspace]\nexclude = ['case.rs']\n";
    fs::write(&parent, excluded).unwrap();
    fs::write(&policy, excluded).unwrap();
    let findings =
        |report: &str| serde_json::from_str::<Value>(report).unwrap()["findings"].clone();
    assert_eq!(findings(&run(root, &args, 1)), findings(&expected));
    run(
        root,
        &[
            "check",
            "--staged",
            "--config",
            "lintpile.toml",
            "--fail-on",
            "warning",
        ],
        0,
    );
    assert_eq!(fs::read_to_string(&policy).unwrap(), excluded);
    fs::remove_file(&policy).unwrap();
    assert_eq!(findings(&run(root, &args, 1)), findings(&expected));
    assert!(!policy.exists());
    assert_eq!(fs::read_to_string(parent).unwrap(), excluded);
    assert_eq!(fs::read(index).unwrap(), before);
}

#[test]
fn staged_gitlinks_cannot_be_hidden_by_diff_preferences() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let child = root.join("Tools");
    fs::create_dir(&child).unwrap();
    let tools = init_git(&child);
    let commit = [
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "--allow-empty",
        "-qm",
        "snapshot",
    ];
    tools(&commit);
    fs::write(
        root.join(".gitmodules"),
        "[submodule \"Tools\"]\npath = Tools\nurl = ../Tools\n",
    )
    .unwrap();
    git(&["config", "diff.ignoreSubmodules", "all"]);
    git(&["add", "lintpile.toml", ".gitmodules", "Tools"]);
    let rejects_link = || {
        let result = super::command(root)
            .args(["check", "--staged"])
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&result.stderr)
            .contains("unsupported staged file mode 160000 for Tools"));
    };
    rejects_link();
    git(&commit);

    // A dirty checkout alone must not change the proposed commit.
    fs::write(child.join("dirty.py"), "breakpoint()\n").unwrap();
    let check = ["check", "--staged", "--format", "json"];
    let report: Value = serde_json::from_str(&run(root, &check, 0)).unwrap();
    assert_eq!(report["metrics"]["files_scanned"], 0);
    tools(&["add", "dirty.py"]);
    tools(&commit);
    git(&["add", "Tools"]);
    rejects_link();
    git(&["config", "--unset", "diff.ignoreSubmodules"]);
    git(&["config", "submodule.Tools.ignore", "all"]);
    fs::write(root.join("regular.py"), "pass\n").unwrap();
    git(&["add", "regular.py"]);
    rejects_link();

    git(&["update-index", "--force-remove", "Tools"]);
    let report: Value = serde_json::from_str(&run(root, &check, 0)).unwrap();
    assert_eq!(report["metrics"]["files_scanned"], 1);
}
