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
        let report: Value = serde_json::from_str(&run(root, &args, code)).unwrap();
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
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "fixture",
    ]);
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
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "fixture",
    ]);
    caller("z");
    let staged = |path: &str, expected| {
        fs::write(
            root.join(path),
            "[package]\nname='editor'\nversion='0.1.0'\n",
        )
        .unwrap();
        git(&["add", path]);
        let report: Value = serde_json::from_str(&run(
            root,
            &["check", "--no-cache", "--format", "agent", "--staged"],
            expected,
        ))
        .unwrap();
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
