use super::*;

#[test]
fn review_grants_separately_from_hidden_findings() {
    let dir = project();
    let root = dir.path();
    let narrow = "# lintpile-ignore-next-line[files/final-newline]\nx=1";
    let broad = "# lintpile-ignore-file[*]\nx=1";
    let compare = |base: &str, candidate: &str, code| {
        fs::write(root.join("old"), base).unwrap();
        fs::write(root.join("new"), candidate).unwrap();
        let result = run(
            root,
            &["suppression-diff", "--path", "game.py", "old", "new"],
            code,
        );
        assert_eq!(fs::read_to_string(root.join("new")).unwrap(), candidate);
        serde_json::from_str::<Value>(&result).unwrap()
    };
    // Neither the candidate policy, a local rule pack nor a wildcard can silence this comparison.
    fs::write(root.join("lintpile.toml"), "not valid toml!").unwrap();
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(root.join("rules/broken.yaml"), "[").unwrap();
    let review = compare(narrow, broad, 1);
    assert_eq!(review["new_file_grants"], 1);
    assert_eq!(review["new_hidden_findings"], 0);
    compare(broad, narrow, 0);
    compare(
        "# lintpile-ignore-file[files/final-newline]\nx=1",
        narrow,
        0,
    );
    compare(
        narrow,
        "# lintpile-ignore-file[files/final-newline]\nx=1",
        1,
    );
    compare(
        narrow,
        &format!("{narrow}\n# lintpile-ignore-file[*] approved"),
        1,
    );
    let redundant = compare("pass\n", "# lintpile-ignore-next-line[*,foo]\npass\n", 1);
    assert_eq!(redundant["new_line_grants"], 1);
    compare("pass\n", "pass  # lintpile-ignore[foo]\n", 1);
    compare(narrow, &format!("\n{narrow}"), 0);
    compare("", "s = '''\n# lintpile-ignore-file[*]\n'''\n", 0);
    let extra = compare(narrow, &format!("{narrow}\n{narrow}"), 1);
    assert_eq!(extra["new_line_grants"], 1);
    let wild = "# lintpile-ignore-next-line[*]\nx=1\n";
    let single = "# lintpile-ignore-next-line[files/final-newline]\nx=1\n";
    compare(wild, single, 0);
    compare(single, wild, 1);
    let reused = compare(wild, &format!("{wild}{single}"), 1);
    assert_eq!(reused["new_line_grants"], 1);
    let split = compare(
        wild,
        &format!("{single}# lintpile-ignore-next-line[other/id]\nx=1\n"),
        1,
    );
    assert_eq!(split["new_line_grants"], 1);
    compare(
        single,
        "# lintpile-ignore-next-line[files/final-newline,other/id]\nx=1\n",
        1,
    );
    let changed = compare(broad, "# lintpile-ignore-file[*]\ny=2", 1);
    assert_eq!(changed["new_file_grants"], 0);
    assert_eq!(changed["new_hidden_findings"], 1);
    let unused = compare("pass\n", "# lintpile-ignore-file[unknown/id]\npass\n", 1);
    assert_eq!(unused["new_file_grants"], 1);
    assert_eq!(unused["new_hidden_findings"], 0);
}

#[test]
fn incomplete_suppression_inputs_are_not_clean() {
    let dir = project();
    let root = dir.path();
    let args = ["suppression-diff", "--path", "game.py", "old", "new"];
    fs::write(root.join("old"), "pass\n").unwrap();
    run(root, &args, 2);
    for bytes in [vec![0], vec![0xff], vec![b'a'; 8 * 1024 * 1024 + 1]] {
        fs::write(root.join("new"), bytes).unwrap();
        run(root, &args, 2);
    }
    fs::write(root.join("new"), "pass\n").unwrap();
    run(root, &args, 0);
    for flags in [
        &["--config", "lintpile.toml"][..],
        &["--no-builtin-rules"],
        &["--rule-dir", "."],
        &["--rule", "local.yml"],
    ] {
        run(root, &[&args[..], flags].concat(), 2);
    }
    let result = command(root)
        .args(args)
        .env("LINTPILE_RULE_DIRS", ".")
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    run(
        root,
        &["suppression-diff", "--path", "game.unknown", "old", "new"],
        2,
    );
}
