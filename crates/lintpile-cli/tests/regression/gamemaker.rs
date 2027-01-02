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

#[test]
fn event_sidecar_uses_the_selected_snapshot_in_both_directions() {
    let owner = "objects/Ship/Ship.yy";
    let script = "objects/Ship/Step_0.gml";
    let object = r#"{"resourceType":"GMObject","resourceVersion":"2.0","name":"Ship","eventList":[{"resourceType":"GMEvent","resourceVersion":"2.0","eventType":3,"eventNum":0}]}"#;
    let dir = project_with(&[(owner, object), (script, "speed = 1;\n")]);
    let root = dir.path();
    let git = init_git(root);
    git(&["add", "lintpile.toml", owner, script]);
    commit_fixture(&git, "declared");
    let hits = |args: &[&str]| {
        shadow_diagnostics(root, args)
            .into_iter()
            .filter(|d| d["rule_id"] == "gamemaker/event-sidecar")
            .collect::<Vec<_>>()
    };
    assert_eq!(hits(&[]), Vec::<super::Value>::new());
    fs::write(root.join(owner), object.replace("Num\":0", "Num\":1")).unwrap();
    let expected = hits(&["--no-cache"]);
    assert_eq!(expected.len(), 1);
    assert_eq!(expected[0]["location"]["path"], script);
    assert_eq!(expected[0]["related"][0]["location"]["path"], owner);
    for scope in [&[][..], &[owner], &[script], &["--changed"]] {
        assert_eq!(hits(scope), expected, "{scope:?}");
    }
    git(&["add", owner]);
    fs::write(root.join(owner), object).unwrap();
    assert_eq!(hits(&["--staged"]), expected);
    assert_eq!(hits(&[]), Vec::<super::Value>::new());
}
