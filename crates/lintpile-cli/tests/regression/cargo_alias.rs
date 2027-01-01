use super::*;

#[test]
fn cargo_workspace_alias_uses_the_selected_snapshot() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    for name in ["game", "tools", "editor"] {
        fs::create_dir_all(root.join(name).join("src")).unwrap();
        fs::write(root.join(name).join("src/lib.rs"), "").unwrap();
        fs::write(
            root.join(name).join("Cargo.toml"),
            format!("[package]\nname='{name}'\nversion='0.1.0'\n"),
        )
        .unwrap();
    }
    let policy = |name: &str| {
        fs::write(
            root.join("lintpile.toml"),
            format!("[[linters.arch.boundaries]]\nfrom='game'\nforbid=['{name}']\n"),
        )
        .unwrap();
    };
    let workspace = |name: &str| {
        fs::write(root.join("Cargo.toml"), format!("[workspace]\nmembers=['game','editor','tools']\n[workspace.dependencies]\ntools={{package='{name}',path='{name}'}}\n")).unwrap();
    };
    let member = |dep: &str| {
        fs::write(
            root.join("game/Cargo.toml"),
            format!("[package]\nname='game'\nversion='0.1.0'\n[dependencies]\ntools={{{dep}}}\n"),
        )
        .unwrap();
    };
    let check = |extra: &[&str], code| {
        let mut args = vec!["check", "--no-cache", "--format", "agent"];
        args.extend(extra);
        let report = run_json(root, &args, code);
        let findings = report["findings"].as_array().unwrap();
        assert_eq!(findings.len(), usize::from(code == 1));
        if let Some(hit) = findings.first() {
            assert_eq!(hit["rule_id"], "arch/forbidden-dependency");
            assert_eq!(hit["file"], "game/Cargo.toml");
            assert_eq!(hit["related"][0]["file"], "editor/Cargo.toml");
        }
    };
    policy("editor");
    workspace("tools");
    member("package='editor',path='../editor'");
    check(&[], 1);
    member("path='../tools'");
    check(&[], 0);
    member("workspace=true");
    git(&["add", "."]);
    commit_fixture(&git, "fixture");
    workspace("editor");
    check(&[], 1);
    git(&["add", "Cargo.toml"]);
    workspace("tools");
    check(&["--staged"], 1);
    check(&[], 0);
    policy("tools");
    workspace("editor");
    check(&[], 0);
    fs::remove_file(root.join("Cargo.toml")).unwrap();
    check(&[], 0);
}

#[test]
fn namesake_target_selection_follows_the_path_in_the_index() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    fs::write(
        root.join("lintpile.toml"),
        "[[linters.arch.boundaries]]\nfrom='game'\nforbid=['editor']\n",
    )
    .unwrap();
    for name in ["a", "z"] {
        fs::create_dir(root.join(name)).unwrap();
        fs::write(
            root.join(name).join("Cargo.toml"),
            "[package]\nname='editor'\n",
        )
        .unwrap();
    }
    let caller = |name: &str| {
        fs::write(
            root.join("Cargo.toml"),
            format!("[package]\nname='game'\n[dependencies]\neditor={{path='{name}'}}\n"),
        )
        .unwrap();
    };
    caller("a");
    git(&["add", "."]);
    commit_fixture(&git, "fixture");
    caller("z");
    let staged = |path: &str, expected| {
        fs::write(
            root.join(path),
            "[package]\nname='editor'\nversion='0.1.0'\n",
        )
        .unwrap();
        git(&["add", path]);
        let report = run_json(
            root,
            &["check", "--no-cache", "--format", "agent", "--staged"],
            expected,
        );
        let findings = report["findings"].as_array().unwrap();
        assert_eq!(findings.len(), usize::from(expected == 1));
        if let Some(hit) = findings.first() {
            assert_eq!(hit["rule_id"], "arch/forbidden-dependency");
            assert_eq!(hit["file"], "Cargo.toml");
            assert_eq!(hit["related"][0]["file"], "a/Cargo.toml");
        }
        git(&["restore", "--staged", path]);
    };
    staged("z/Cargo.toml", 0);
    staged("a/Cargo.toml", 1);
}

#[test]
fn staged_workspace_owner_exposes_only_cycles_using_its_edge() {
    let dir = project_with(&[
        ("lintpile.toml", "[workspace]\nvcs='git'\ninclude=['**/Cargo.toml']\n[linters.arch]\ncheck_circular_dependencies=true\n"),
        ("game/Cargo.toml", "[package]\nname='game'\n[dependencies]\napi.workspace=true\n"),
        ("editor/Cargo.toml", "[package]\nname='editor'\n[dependencies]\ngame={path='../game'}\n"),
        ("shared/Cargo.toml", "[package]\nname='shared'\n"),
    ]);
    let root = dir.path();
    let git = init_git(root);
    let workspace = |name: &str| {
        fs::write(root.join("Cargo.toml"), format!("[workspace]\nmembers=['game','editor','shared']\n[workspace.dependencies]\napi={{package='{name}',path='{name}'}}\n")).unwrap();
    };
    let check = |scope: &[&str], code| {
        let mut args = vec![
            "check",
            "--no-cache",
            "--require-source",
            "--format",
            "agent",
        ];
        args.extend(scope);
        run_json(root, &args, code)["findings"].clone()
    };
    workspace("shared");
    git(&["add", "."]);
    commit_fixture(&git, "clean");
    workspace("editor");
    let full = check(&[], 1);
    assert_eq!(full[0]["rule_id"], "arch/no-circular-dependencies");
    git(&["add", "Cargo.toml"]);
    workspace("shared");
    assert_eq!(check(&["--staged"], 1), full);
    assert_eq!(full[0]["related"][0]["file"], "game/Cargo.toml");
    assert_eq!(full[0]["related"][1]["file"], "Cargo.toml");
    assert_eq!(check(&[], 0), serde_json::json!([]));

    // The same group now exists independently of the incoming edge from shared.
    fs::write(
        root.join("game/Cargo.toml"),
        "[package]\nname='game'\n[dependencies]\neditor={path='../editor'}\n",
    )
    .unwrap();
    fs::write(
        root.join("shared/Cargo.toml"),
        "[package]\nname='shared'\n[dependencies]\napi.workspace=true\n",
    )
    .unwrap();
    workspace("editor");
    let direct = check(&[], 1);
    assert_eq!(direct[0]["fingerprint"], full[0]["fingerprint"]);
    assert_eq!(direct[0]["related"].as_array().unwrap().len(), 1);
    assert_eq!(check(&["Cargo.toml"], 0), serde_json::json!([]));
}
