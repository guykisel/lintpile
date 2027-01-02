use super::{commit_fixture, fs, init_git, project_with, shadow_diagnostics};

#[test]
fn gamemaker_registration_follows_selected_and_staged_descriptors() {
    let project = r#"{"resourceType":"GMProject","resourceVersion":"2.0","resources":[{"id":{"name":"Ship","path":"objects/Ship.yy",},},]}"#;
    let ship = r#"{"resourceType":"GMObject","resourceVersion":"2.0","name":"Ship",}"#;
    let dir = project_with(&[("demo.yyp", project), ("objects/Ship.yy", ship)]);
    let root = dir.path();
    let findings = |args: &[&str]| {
        shadow_diagnostics(root, args)
            .into_iter()
            .filter(|d| d["linter"] == "gamemaker")
            .collect::<Vec<_>>()
    };
    let git = init_git(root);
    git(&["add", "lintpile.toml", "demo.yyp", "objects/Ship.yy"]);
    commit_fixture(&git, "registered");
    let descriptor = root.join("objects/Ship.yy");
    fs::write(&descriptor, ship.replace("Ship", "Boat")).unwrap();
    let expected = findings(&["--no-cache"]);
    assert_eq!(expected.len(), 1);
    assert_eq!(expected[0]["rule_id"], "gamemaker/resource-name");
    assert_eq!(expected[0]["location"]["path"], "demo.yyp");
    for scope in [&[][..], &["objects/Ship.yy"], &["demo.yyp"], &["--changed"]] {
        assert_eq!(findings(scope), expected);
    }
    git(&["add", "objects/Ship.yy"]);
    fs::write(&descriptor, ship).unwrap();
    assert_eq!(findings(&["--staged"]), expected);
    assert_eq!(findings(&[]), Vec::<super::Value>::new());
    fs::write(root.join("demo.yyp"), project.replace("Ship.yy", "ship.yy")).unwrap();
    let case = findings(&["demo.yyp"]);
    assert_eq!(case.len(), 1);
    assert_eq!(case[0]["rule_id"], "gamemaker/resource-path-case");
}
