use super::registration::{catalog, registration};
use super::{commit_fixture, fs, init_git, project, run, run_json, TestRepo, Value};

#[test]
fn pending_changelist_is_a_perforce_only_read_only_scope() {
    let dir = project();
    let root = dir.path();
    for vcs in ["git", "none", "lore"] {
        run(root, &["check", "--vcs", vcs, "--changelist", "default"], 2);
    }
    for other in ["--staged", "--changed", "--since=1", "test.py"] {
        run(root, &["check", "--changelist", "4", other], 2);
    }
    run(root, &["fix", "--changelist", "4"], 2);
}

#[test]
fn check_staged_reads_index_including_snippets() {
    let name = "partial staged.py";
    let repo = TestRepo::new(&[(name, b"breakpoint()\n")]);
    let root = repo.root();
    let path = root.join(name);
    repo.git(&["add", "--", name, "lintpile.toml"]);
    repo.write_files(&[(name, b"pass\n")]);
    let check = || {
        let json = run_json(root, &["check", "--staged", "--format", "agent"], 1);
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
fn fixture_commits_only_the_staged_bytes() {
    let repo = TestRepo::new(&[("Art/tile.bin", b"\xff\0\n")]);
    assert_eq!(
        fs::read(repo.root().join("Art/tile.bin")).unwrap(),
        b"\xff\0\n"
    );
    repo.git(&["add", "Art/tile.bin"]);
    repo.write_files(&[
        ("Art/tile.bin", b"working copy"),
        ("notes.txt", b"untracked"),
    ]);
    repo.commit_fixture("base");
    assert_eq!(
        repo.git_bytes(&[
            "--no-replace-objects",
            "cat-file",
            "blob",
            "HEAD:Art/tile.bin"
        ]),
        b"\xff\0\n"
    );
    assert_eq!(repo.git(&["ls-files"]), "Art/tile.bin\n");
    assert_eq!(
        fs::read(repo.root().join("Art/tile.bin")).unwrap(),
        b"working copy"
    );
}

#[test]
fn git_fixtures_ignore_parent_repository_and_user_templates() {
    let outer = project();
    let root = outer.path();
    let git = init_git(root);
    git(&["add", "lintpile.toml"]);
    fs::write(root.join("lintpile.toml"), "# not staged\n").unwrap();
    let index = root.join(".git/index");
    let config = root.join(".git/config");
    let before = (fs::read(&index).unwrap(), fs::read(&config).unwrap());
    let scratch = root.join("scratch");
    fs::create_dir(&scratch).unwrap();
    let discovery = super::fixture_command(&scratch, "git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .unwrap();
    assert!(!discovery.status.success(), "{discovery:?}");

    // Exercise the real staged test in a child so the alternate home cannot
    // affect other tests in this process. No hook or executable template.
    let home = root.join("home");
    let info = home.join("template/info");
    fs::create_dir_all(&info).unwrap();
    fs::write(info.join("exclude"), "lintpile.toml\n").unwrap();
    fs::write(
        home.join(".gitconfig"),
        "[init]\n templateDir = ~/template\n",
    )
    .unwrap();
    let alternate_home = |mut child: std::process::Command| {
        child
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("XDG_CONFIG_HOME", &home)
            .env("GIT_CONFIG_NOSYSTEM", "1");
        child
    };
    // Positive control: ordinary Git in this home really does copy the marker.
    let control = root.join("control");
    fs::create_dir(&control).unwrap();
    let init = alternate_home(super::tool_command(&control, "git"))
        .args(["init", "-q"])
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    assert_eq!(
        fs::read(control.join(".git/info/exclude")).unwrap(),
        b"lintpile.toml\n"
    );
    let result = alternate_home(super::tool_command(
        &scratch,
        std::env::current_exe().unwrap(),
    ))
    .env("TEMP", &scratch)
    .env("TMP", &scratch)
    .env("TMPDIR", &scratch)
    .env("GIT_DIR", root.join(".git"))
    .env("GIT_WORK_TREE", root)
    .env("GIT_INDEX_FILE", &index)
    .args([
        "--exact",
        "staged::check_staged_reads_index_including_snippets",
    ])
    .output()
    .unwrap();
    assert_eq!(
        before,
        (fs::read(index).unwrap(), fs::read(config).unwrap())
    );
    assert_eq!(
        fs::read(root.join("lintpile.toml")).unwrap(),
        b"# not staged\n"
    );
    assert!(result.status.success(), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stdout).contains("1 passed"),
        "{result:?}"
    );
}

#[test]
fn staged_batch_keeps_repeated_blobs_at_distinct_paths_after_binary_and_empty_files() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    fs::write(root.join(".gitattributes"), "* -text\n").unwrap();
    fs::write(root.join("a.bin"), [0, 10, 255, 13].repeat(32_768)).unwrap();
    fs::write(root.join("b.txt"), []).unwrap();
    let paths = ["c one.py", "d.py"];
    for path in paths {
        fs::write(root.join(path), "breakpoint()\n").unwrap();
    }
    git(&["add", "."]);
    let index = root.join(".git/index");
    let before = fs::read(&index).unwrap();
    for path in paths {
        fs::write(root.join(path), "pass\n").unwrap();
    }
    let json = run_json(root, &["check", "--staged", "--format", "agent"], 1);
    let hits: Vec<_> = json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|hit| hit["snippet"] == "breakpoint()")
        .map(|hit| hit["file"].as_str().unwrap())
        .collect();
    assert_eq!(hits, paths, "{json}");
    assert_eq!(fs::read(index).unwrap(), before);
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
    commit_fixture(&git, "base");
    git(&["mv", "old.py", "tmp.py"]);
    git(&["mv", "tmp.py", "Old.py"]);
    git(&["rm", "gone.py"]);
    fs::write(root.join("rules/local.yaml"), "broken: [").unwrap();
    fs::write(root.join("baseline.json"), "invalid").unwrap();
    let json = run_json(root, &["check", "--staged", "--format", "agent"], 1);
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
    let report = run_json(root, &check, 0);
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
    let report = run_json(root, &check, 0);
    assert_eq!(report["metrics"]["files_scanned"], 1);
}

#[test]
fn staged_ignores_local_git_replacements_for_inventory_policy_and_blobs() {
    let repo = TestRepo::new(&[("quiet.py", b"pass\n")]);
    let root = repo.root();
    repo.git(&["add", "quiet.py", "lintpile.toml"]);
    repo.commit_fixture("base");
    fs::write(root.join("game.py"), "breakpoint()\n").unwrap();
    repo.git(&["add", "game.py"]);
    let check = || {
        let json = run_json(root, &["check", "--staged", "--format", "agent"], 1);
        assert_eq!(json["findings"][0]["file"], "game.py");
        assert_eq!(json["findings"][0]["snippet"], "breakpoint()");
    };
    check();
    // A substituted base tree would make the cached diff empty.
    let tree = repo.git(&["write-tree"]);
    repo.git(&["replace", "HEAD^{tree}", tree.trim()]);
    check();
    repo.git(&["replace", "-d", "HEAD^{tree}"]);

    // Read policy separately, then copy the selected blob alone and in a batch.
    repo.git(&["replace", ":lintpile.toml", ":quiet.py"]);
    check();
    repo.git(&["replace", ":game.py", ":quiet.py"]);
    check();
    fs::write(root.join("other.py"), "x = 1\n").unwrap();
    repo.git(&["add", "other.py"]);
    check();
}

#[cfg(feature = "arch")]
#[test]
fn generated_unity_cycle_keeps_the_editable_member_across_scopes() {
    assert_eq!(
        unity_cycle_with_preamble(""),
        unity_cycle_with_preamble("\u{feff}")
    );
}

#[cfg(feature = "arch")]
fn unity_cycle_with_preamble(preamble: &str) -> Value {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let output = "Assets/Generated/Output.asmdef";
    let more = "Assets/Generated/More.asmdef";
    let editable = "Assets/Runtime/Editable.asmdef";
    fs::create_dir_all(root.join("Assets/Generated")).expect("create generated directory");
    fs::create_dir_all(root.join("Assets/Runtime")).expect("create runtime directory");
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='git'\n[targets]\nunity='6000.7.1'\n",
    )
    .expect("write Unity config");
    let write = |path: &str, name: &str, references: &[&str]| {
        let manifest = serde_json::json!({"name": name, "references": references});
        // A file-level warning distinguishes selected output from graph context.
        let padding = if path == output { "  " } else { "" };
        let prefix = if path == more { preamble } else { "" };
        fs::write(root.join(path), format!("{prefix}{manifest}{padding}\n"))
            .expect("write assembly");
    };
    write(output, "A", &[]);
    write(more, "B", &["C"]);
    write(editable, "C", &["A"]);
    git(&["add", "Assets", "lintpile.toml"]);
    commit_fixture(&git, "base");

    let check = |scope: &[&str], exit| {
        let mut args = vec!["check", "--no-cache", "--format", "json"];
        args.extend_from_slice(scope);
        let report = run_json(root, &args, exit);
        if !scope.is_empty() {
            assert_eq!(report["metrics"]["files_scanned"], 1, "{scope:?}");
        }
        report["diagnostics"]
            .as_array()
            .expect("diagnostics array")
            .clone()
    };
    assert_eq!(check(&[editable], 0), Vec::<Value>::new());
    write(output, "A", &["B"]);
    git(&["add", output]);

    let cycle = |scope: &[&str]| {
        let mut hits = check(scope, 1);
        if scope.is_empty() && !preamble.is_empty() {
            let bom = hits
                .iter()
                .position(|d| d["rule_id"] == "files/no-bom")
                .expect("BOM warning on unchanged assembly");
            assert_eq!(
                hits.remove(bom)["location"]["path"]
                    .as_str()
                    .expect("BOM path")
                    .replace('\\', "/"),
                more
            );
        }
        if scope != [editable] {
            let warning = hits
                .iter()
                .position(|d| d["rule_id"] == "files/no-trailing-whitespace")
                .expect("selected generated output");
            let location = &hits.remove(warning)["location"]["path"];
            assert_eq!(
                location
                    .as_str()
                    .expect("whitespace path")
                    .replace('\\', "/"),
                output
            );
        }
        assert_eq!(hits.len(), 1, "{scope:?}");
        let mut hit = hits.pop().expect("one cycle");
        assert_eq!(hit["rule_id"], "arch/no-circular-dependencies");
        assert_eq!(
            hit["related"].as_array().expect("related locations").len(),
            2
        );
        // The selected editable member can be the *last* related location.
        for (pointer, expected) in [
            ("/location/path", output),
            ("/related/0/location/path", more),
            ("/related/1/location/path", editable),
        ] {
            let path = hit.pointer_mut(pointer).expect("cycle location");
            assert_eq!(
                path.as_str().expect("assembly path").replace('\\', "/"),
                expected
            );
            *path = expected.into();
        }
        hit
    };
    let full = cycle(&[]);
    assert!(full["fingerprint"].is_string());
    assert_eq!(cycle(&[editable]), full);
    assert_eq!(cycle(&["--changed"]), full);
    // Clear both a selected and an unchanged edge on disk, not in the index.
    write(output, "A", &[]);
    write(editable, "C", &[]);
    assert_eq!(check(&[editable], 0), Vec::<Value>::new());
    assert_eq!(cycle(&["--staged"]), full);
    full
}

#[test]
fn staged_snapshot_failure_names_operation_and_preserves_input() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let path = root.join("tile.py");
    fs::write(&path, "breakpoint()\n").unwrap();
    git(&["add", "."]);
    fs::write(&path, "pass\n").unwrap();
    let args = ["check", "--staged", "--format", "json"];
    // A regular file cannot hold the temporary snapshot, even as root.
    let output = super::command(root)
        .env("TMPDIR", &path)
        .env("TMP", &path)
        .env("TEMP", &path)
        .args(args)
        .output()
        .expect("run staged check with unusable temporary directory");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(output.stdout, b"");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("extract staged policy: create snapshot directory:"),
        "{error}"
    );
    assert!(error.contains("os error"), "{error}");
    let report = run(root, &args, 1);
    assert!(report.contains("smells/python-breakpoint"));
    assert_eq!(fs::read(path).unwrap(), b"pass\n");
}

fn png_findings(root: &std::path::Path) -> Vec<Value> {
    staged_findings(root, "files/git-text-png")
}

fn staged_findings(root: &std::path::Path, rule: &str) -> Vec<Value> {
    let report = run_json(root, &["check", "--staged", "--format", "json"], 0);
    report["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .filter(|d| d["rule_id"] == rule)
        .cloned()
        .collect::<Vec<_>>()
}

#[test]
fn staged_git_text_compares_only_unchanged_assets_at_risk() {
    let header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    let repo = TestRepo::new(&[
        (".gitattributes", b"* -text\n"),
        ("UI/menu.apng", header),
        ("UI/stable.png", header),
        ("World/map.png", header),
    ]);
    repo.git(&["add", "."]);
    // All images share one blob. Only the UI paths need their old policies.
    repo.write_files(&[
        ("Art/.gitattributes", b"* bad?name\n"),
        ("UI/.gitattributes", b"stable.png text eol=crlf\n"),
        ("World/.gitattributes", b"* bad?name\n"),
    ]);
    repo.git(&[
        "add",
        "Art/.gitattributes",
        "UI/.gitattributes",
        "World/.gitattributes",
    ]);
    repo.commit_fixture("base");
    repo.write_files(&[
        ("Art/.gitattributes", b"* -text\n"),
        ("Art/tile.png", header),
        ("UI/.gitattributes", b"* text eol=crlf\n"),
        ("World/.gitattributes", b"* -text\n"),
    ]);
    repo.git(&["add", "Art", "UI/.gitattributes", "World/.gitattributes"]);
    let findings = png_findings(repo.root());
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["location"]["path"], "UI/menu.apng");

    // Conversion on a new asset needs no comparison, unlike an unchanged one.
    repo.write_files(&[("Art/.gitattributes", b"* text eol=crlf\n")]);
    repo.git(&["add", "Art/.gitattributes"]);
    let findings = png_findings(repo.root());
    assert_eq!(findings.len(), 2);
    assert_eq!(findings[0]["location"]["path"], "Art/tile.png");
    assert_eq!(findings[1]["location"]["path"], "UI/menu.apng");

    repo.write_files(&[("World/.gitattributes", b"* text eol=crlf\n")]);
    repo.git(&["add", "World/.gitattributes"]);
    run(repo.root(), &["check", "--staged"], 2);
}

#[test]
fn staged_git_text_checks_png_bytes_and_versioned_policy() {
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0\x90wS\xde\0\0\0\x0cIDATx\x9cc```\0\0\0\x04\0\x01\xf6\x178U\0\0\0\0IEND\xaeB`\x82";
    let repo = TestRepo::new(&[
        (".gitattributes", b"*.png -text\n"),
        ("Art/one tile.png", png),
        ("Art/example.png", b"not an image\n"),
        ("Art/signature-only.png", &png[..8]),
        ("Art/jpeg.png", b"\xff\xd8\xff\xe0\0\x10JFIF"),
        (
            "Art/pointer.png",
            b"version https://git-lfs.github.com/spec/v1\n",
        ),
    ]);
    let root = repo.root();
    let attrs = root.join("Art/.gitattributes");
    repo.git(&["add", "."]);
    repo.commit_fixture("base");
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/attributes"), "*.png -text !eol\n").unwrap();
    fs::write(root.join("Art/one tile.png"), "contrary checkout").unwrap();
    for (policy, expected) in [
        ("text eol=crlf", Some("export")),
        ("text eol=lf", Some("staging")),
        ("!text eol=crlf", Some("export")),
        ("eol=crlf", None),
        ("text=auto eol=crlf", None),
        ("-text", None),
        ("text filter=external eol=crlf", None),
        ("text working-tree-encoding=UTF-8", None),
    ] {
        fs::write(&attrs, format!("*.png {policy}\n")).unwrap();
        repo.git(&["add", "Art/.gitattributes"]);
        fs::write(&attrs, "*.png -text\n").unwrap();
        eprintln!("staged PNG policy: {policy}");
        let findings = png_findings(root);
        assert_eq!(findings.len(), usize::from(expected.is_some()), "{policy}");
        if let Some(word) = expected {
            assert!(findings[0]["message"].as_str().unwrap().contains(word));
            assert_eq!(findings[0]["location"]["path"], "Art/one tile.png");
            assert!(findings[0]["fix"].is_null());
        }
    }
    // Git warns about an invalid attribute name but can still exit successfully.
    fs::write(&attrs, "*.png bad?name\n").unwrap();
    repo.git(&["add", "Art/.gitattributes"]);
    run(root, &["check", "--staged"], 2);
    fs::remove_file(root.join(".git/info/attributes")).unwrap();
    fs::write(&attrs, "fresh.png text eol=lf\n").unwrap();
    fs::write(root.join("Art/fresh.png"), png).unwrap();
    repo.git(&[
        "-c",
        "core.safecrlf=false",
        "add",
        "Art/.gitattributes",
        "Art/fresh.png",
    ]);
    eprintln!("staged PNG policy: newly staged fresh.png");
    let findings = png_findings(root);
    assert_eq!(findings.len(), 1);
    // A staged-only diagnostic must also be discoverable in the CLI registry.
    let rules = catalog(root);
    let rule = registration(&rules, &findings[0]);
    assert_eq!(rule["default_severity"], findings[0]["severity"]);
    assert_eq!(rule["fixable"], false);
    assert!(findings[0]["message"]
        .as_str()
        .unwrap()
        .contains("normalized"));
    assert_eq!(fs::read(root.join("Art/fresh.png")).unwrap(), png);
}

#[test]
fn staged_apng_checks_new_assets_and_unchanged_animation_headers() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let header = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    let policy = root.join(".gitattributes");
    fs::write(&policy, "*.apng text eol=lf\nidle.APNG -text\n").unwrap();
    fs::write(root.join("idle.APNG"), header).unwrap();
    fs::write(root.join("short.apng"), &header[..8]).unwrap();
    fs::write(root.join("example.apng"), "not an image\n").unwrap();
    fs::write(
        root.join("pointer.apng"),
        "version https://git-lfs.github.com/spec/v1\n",
    )
    .unwrap();
    git(&["-c", "core.safecrlf=false", "add", "."]);
    assert_eq!(png_findings(root).len(), 0);
    commit_fixture(&git, "base");

    // A new file alone must activate the check under an existing policy.
    fs::write(root.join("run.apng"), header).unwrap();
    git(&["-c", "core.safecrlf=false", "add", "run.apng"]);
    let findings = png_findings(root);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["location"]["path"], "run.apng");
    assert!(findings[0]["message"]
        .as_str()
        .unwrap()
        .contains("normalized"));
    assert_eq!(fs::read(root.join("run.apng")).unwrap(), header);
    commit_fixture(&git, "base");

    // Changing only the policy can damage a previously safe animation on export.
    fs::write(&policy, "*.apng text eol=lf\nidle.APNG text eol=crlf\n").unwrap();
    git(&["add", ".gitattributes"]);
    let findings = png_findings(root);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["location"]["path"], "idle.APNG");
    assert!(findings[0]["message"].as_str().unwrap().contains("export"));
    assert!(findings[0]["fix"].is_null());
}

#[test]
fn staged_png_policy_compares_inherited_attributes_and_respects_scope() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    fs::create_dir(root.join("Art")).unwrap();
    let policy = root.join(".gitattributes");
    fs::write(&policy, "*.png text eol=crlf\n").unwrap();
    fs::write(root.join("Art/.gitattributes"), "*.png -text\n").unwrap();
    fs::write(root.join("Art/tile.png"), b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
    git(&["add", "."]);
    commit_fixture(&git, "base");
    git(&["rm", "-q", "Art/.gitattributes"]);
    assert_eq!(png_findings(root).len(), 1);
    for config in [
        "[workspace]\nexclude = ['Art/*.png']\n",
        "[linters.files]\nenabled = false\n",
        "[rules]\n'files/git-text-png' = 'off'\n",
    ] {
        fs::write(root.join("lintpile.toml"), config).unwrap();
        git(&["add", "lintpile.toml"]);
        assert_eq!(png_findings(root).len(), 0);
    }
    git(&["reset", "-q", "HEAD", "--", "lintpile.toml"]);
    commit_fixture(&git, "base");
    fs::write(&policy, "*.png text eol=crlf\n*.txt text\n").unwrap();
    git(&["add", ".gitattributes"]);
    assert_eq!(png_findings(root).len(), 0);
}

#[test]
fn staged_symlink_loss_requires_same_path_and_blob() {
    let repo = TestRepo::new(&[]);
    let root = repo.root();
    // Make real Git link entries without creating or resolving OS links.
    let blob = |bytes: &[u8]| {
        fs::write(root.join("input"), bytes).unwrap();
        repo.git(&["hash-object", "-w", "--no-filters", "input"])
            .trim()
            .to_owned()
    };
    let stage = |mode: &str, oid: &str, name: &str| {
        repo.git(&["update-index", "--add", "--cacheinfo", mode, oid, name]);
    };
    let target = blob(b"tile.raw");
    repo.git(&["add", "lintpile.toml"]);
    for path in [
        "one tile.ref",
        "tool",
        "copy",
        "edited",
        "lf",
        "crlf",
        "removed",
        "moved",
        "excluded",
        "unchanged",
    ] {
        stage("120000", &target, path);
    }
    stage("100644", &target, "ordinary");
    repo.commit_fixture("base");
    for path in ["one tile.ref", "excluded"] {
        stage("100644", &target, path);
    }
    stage("100755", &target, "tool");
    stage("100755", &target, "ordinary");
    stage("100644", &blob(b"\x89PNG\r\n\x1a\n"), "copy");
    stage("100644", &blob(b"tile.txt"), "edited");
    stage("100644", &blob(b"tile.raw\n"), "lf");
    stage("100644", &blob(b"tile.raw\r\n"), "crlf");
    repo.git(&["update-index", "--force-remove", "removed", "moved"]);
    stage("100644", &target, "new-name");
    fs::write(root.join("one tile.ref"), b"contrary checkout").unwrap();
    let config = |text: &str| {
        fs::write(root.join("lintpile.toml"), text).unwrap();
        repo.git(&["add", "lintpile.toml"]);
    };
    config("[workspace]\nexclude = ['excluded']\n");
    let check = || {
        let tree = repo.git(&["write-tree"]);
        let report = run_json(root, &["check", "--staged", "--format", "json"], 0);
        assert_eq!(repo.git(&["write-tree"]), tree);
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["rule_id"] == "files/lost-symlink")
            .cloned()
            .collect::<Vec<_>>()
    };
    let hits = check();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0]["location"]["path"], "one tile.ref");
    assert_eq!(hits[1]["location"]["path"], "tool");
    assert_eq!(check(), hits);
    let rules = catalog(root);
    for hit in hits {
        let rule = registration(&rules, &hit);
        assert_eq!(rule["fixable"], false);
        assert_eq!(hit["severity"], "warning");
        assert_eq!(hit["severity"], rule["default_severity"]);
        assert_eq!(hit["category"], "correctness");
        assert!(hit["fix"].is_null());
    }
    config("[rules]\n'files/lost-symlink' = 'off'\n");
    assert_eq!(check().len(), 0);
    config("[linters.files]\nenabled = false\n");
    assert_eq!(check().len(), 0);
    assert_eq!(
        fs::read(root.join("one tile.ref")).unwrap(),
        b"contrary checkout"
    );
}

#[test]
fn staged_dot_policy_keeps_the_tracked_studio_rule() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let layer = root.join("studio-rules/cook.yaml");
    fs::create_dir(root.join("studio-rules")).unwrap();
    fs::write(
        &layer,
        include_str!("../../../../examples/studio/studio-rules/cook.yaml"),
    )
    .unwrap();
    let source = root.join("cook.py");
    fs::write(&source, "pass\n").unwrap();
    git(&["add", "."]);
    commit_fixture(&git, "base");
    let configure = |path: &str| {
        fs::write(
            root.join("lintpile.toml"),
            format!("[workspace]\ninclude=['*.py']\n[linters.yaml]\nrule_dirs=['{path}']\n"),
        )
        .unwrap();
        git(&["add", "lintpile.toml"]);
    };
    fs::write(&source, "cook_assets()\n").unwrap();
    git(&["add", "cook.py"]);
    configure("studio-rules");
    let scan = |scope: &str, code| -> Value {
        let report = run_json(root, &["check", "--format", "json", scope], code);
        report["diagnostics"].clone()
    };
    let expected = scan("cook.py", 1);
    assert_eq!(expected[0]["rule_id"], "studio/explicit-cook-target");
    fs::write(&layer, "broken: [").unwrap();
    for path in [
        "studio-rules",
        "./studio-rules",
        "././studio-rules/",
        "./studio-rules/cook.yaml",
        ".",
    ] {
        configure(path);
        let index = root.join(".git/index");
        let before = fs::read(&index).unwrap();
        assert_eq!(scan("--staged", 1), expected, "{path}");
        assert_eq!(fs::read(index).unwrap(), before);
    }
    run(root, &["check", "--staged", "--config", "lintpile.toml"], 2);
    fs::write(&source, "cook_assets(target)\n").unwrap();
    git(&["add", "cook.py"]);
    assert_eq!(scan("--staged", 0), serde_json::json!([]));
    for invalid in ["./../outside", root.to_str().unwrap()] {
        configure(invalid);
        run(root, &["check", "--staged"], 2);
    }
}

#[test]
fn staged_dot_policy_uses_only_the_proposed_baseline() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let config = root.join("lintpile.toml");
    let policy = "[workspace]\ninclude=['*.txt']\n";
    fs::write(&config, policy).unwrap();
    fs::write(root.join("hero.txt"), "hero").unwrap();
    let args = ["check", "--format", "json", "--fail-on", "warning"];
    run(
        root,
        &[&args[..], &["--write-baseline", "known.json"]].concat(),
        1,
    );
    let baseline = root.join("known.json");
    let approved = fs::read(&baseline).unwrap();
    fs::write(&config, format!("{policy}baseline='./known.json'\n")).unwrap();
    git(&["add", "lintpile.toml", "hero.txt", "known.json"]);
    let staged = [&args[..], &["--staged"]].concat();
    let check = |code, count: usize| {
        let report = run_json(root, &staged, code);
        assert_eq!(report["metrics"]["diagnostics_baselined"], count);
    };
    fs::write(&baseline, r#"{"version":1,"fingerprints":[]}"#).unwrap();
    check(0, 1);
    let working = fs::read(&baseline).unwrap();
    run(
        root,
        &[&staged[..], &["--output", "known.json"]].concat(),
        2,
    );
    assert_eq!(fs::read(&baseline).unwrap(), working);
    check(0, 1);
    git(&["add", "known.json"]);
    fs::write(&baseline, approved).unwrap();
    check(1, 0);
    git(&["rm", "--cached", "-f", "known.json"]);
    run(root, &staged, 2);
}

#[test]
fn explicit_and_indexed_graph_snippets_respect_file_privacy() {
    let repo = TestRepo::new(&[
        (
            "lintpile.toml",
            br#"[workspace]
vcs="git"
[linters.identifiers.actions]
catalog={path="actions.json",records="actions",field="name"}
calls=[{path="game/tool.py",function="press"}]
"#,
        ),
        (
            "actions.json",
            b"{\"actions\":[{\"name\":\"jump_heavy\"}]}\n",
        ),
        (
            "rules/private.yaml",
            &fs::read(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../examples/telemetry-privacy/privacy-rules/python.yaml"
            ))
            .unwrap(),
        ),
        (
            "game/tool.py",
            b"press(\"jump_haevy\") # PRIVATE_MARK\nspan.set_attribute(\"test\", player.email)\n",
        ),
    ]);
    let root = repo.root();
    repo.git(&["add", "."]);
    for format in ["agent", "human"] {
        let check = |scope: &[&str]| {
            let mut args = vec!["check", "--shadow", "--no-cache", "--format", format];
            args.extend(scope);
            let report = run(root, &args, 0);
            assert!(report.contains("identifiers/unknown"));
            assert!(report.contains("privacy/python-contact-attribute"));
            assert!(!report.contains("PRIVATE_MARK"));
        };
        check(&[]);
        check(&["game/tool.py"]);
        check(&["--staged"]);
    }
    repo.write_files(&[("game/tool.py", b"press(\"jump_haevy\") # PUBLIC_MARK\n")]);
    let report = run(root, &["check", "--shadow", "--format", "agent"], 0);
    assert!(report.contains("PUBLIC_MARK"));
}

#[path = "staged_lfs.rs"]
mod lfs;
