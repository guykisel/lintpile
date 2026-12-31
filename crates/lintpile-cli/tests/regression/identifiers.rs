use super::{
    commit_fixture, fs, init_git, project, project_with, run, shadow_diagnostics, Path, TempDir,
    Value,
};

const CFG: &str = r#"[linters.identifiers.actions]
catalog = { path = "actions.json", records = "actions", field = "name" }
references = [{ path = "bindings.toml", field = "action" }]
calls = [{ path = "player.py", function = "input.press" }]
external_ids = ["mod_jump"]
"#;
const ACTIONS: &str = r#"{"actions":[{"name":"jump_heavy"},{"name":"dash"}]}"#;
const SCRIPT: &str = "# menué\ninput.press('jump_haevy')\ninput.press('dash')\ninput.press('mod_jump')\ninput.press(runtime)\nother.press('unknown')\ndef preview(input):\n    input.press('unknown')\n";

fn catalog_project() -> TempDir {
    project_with(&[
        ("lintpile.toml", CFG),
        ("actions.json", ACTIONS),
        ("bindings.toml", "action = 'jump_haevy'\n"),
        ("player.py", SCRIPT),
    ])
}

#[track_caller]
fn hits(root: &Path, args: &[&str]) -> Vec<Value> {
    shadow_diagnostics(root, args)
        .into_iter()
        .filter(|d| {
            d["rule_id"]
                .as_str()
                .is_some_and(|x| x.starts_with("identifiers/"))
        })
        .collect()
}

#[test]
fn identifiers_resolve_data_and_script_references_and_preserve_source_spans() {
    let dir = catalog_project();
    let root = dir.path();
    let full = hits(root, &["--no-cache"]);
    assert_eq!(full.len(), 2, "{full:?}");
    for (d, file) in full.iter().zip(["bindings.toml", "player.py"]) {
        assert_eq!(d["rule_id"], "identifiers/unknown");
        assert_eq!(d["location"]["path"], file);
        assert_eq!(d["confidence"], "medium");
        assert!(d["fix"].is_null());
        assert!(d["message"].as_str().unwrap().contains("jump_heavy"));
        let src = fs::read_to_string(root.join(file)).unwrap();
        let pos = src.find("jump_haevy").unwrap() - 1;
        assert_eq!(d["location"]["span"]["start"], pos);
        assert_eq!(d["location"]["span"]["end"], pos + 12);
        let related = &d["related"][0]["location"];
        assert_eq!(related["path"], "actions.json");
        assert_eq!(
            related["span"]["start"],
            ACTIONS.find("jump_heavy").unwrap() - 1
        );
        assert_eq!(hits(root, &[file]), vec![d.clone()]);
    }
    assert_eq!(hits(root, &["actions.json"]), full);
    assert_eq!(hits(root, &[]), full);
    fs::write(root.join("actions.json"), ACTIONS.replace("heavy", "haevy")).unwrap();
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
}

#[test]
fn identifiers_keep_unknowns_without_guessing_through_ties_or_partial_catalogs() {
    let dir = catalog_project();
    let root = dir.path();
    let catalog = root.join("actions.json");
    for data in [
        r#"{"actions":[{"name":"jump_heavy"},{"name":"jump_haevyy"}]}"#,
        r#"{"actions":[]}"#,
    ] {
        fs::write(&catalog, data).unwrap();
        let refs = hits(root, &["bindings.toml"]);
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0]["rule_id"], "identifiers/unknown");
        assert!(!refs[0]["message"]
            .as_str()
            .unwrap()
            .contains("Did you mean"));
        assert_eq!(refs[0]["related"][0]["location"]["path"], "actions.json");
    }
    for data in [
        "{",
        "{}",
        "\0",
        r#"{"actions":[{}, {"name":"jump_heavy"}]}"#,
        r#"{"actions":[{"name":"jump_heavy"},{"name":"jump_heavy"}]}"#,
        r#"{"actions":[],"\u0061ctions":[]}"#,
        r#"{"actions":[{"name":123}]}"#,
    ] {
        fs::write(&catalog, data).unwrap();
        let ds = hits(root, &["bindings.toml"]);
        assert_eq!(ds.len(), 1, "{data:?} {ds:?}");
        assert_eq!(ds[0]["rule_id"], "identifiers/incomplete");
        assert_eq!(ds[0]["location"]["path"], "actions.json");
    }
    fs::remove_file(&catalog).unwrap();
    assert_eq!(
        hits(root, &["bindings.toml"])[0]["rule_id"],
        "identifiers/incomplete"
    );
    fs::write(root.join("unrelated.txt"), "hello\n").unwrap();
    assert_eq!(hits(root, &["unrelated.txt"]), Vec::<Value>::new());
}

#[test]
fn identifiers_provider_only_stage_rechecks_unchanged_consumers_against_the_index() {
    let dir = catalog_project();
    let root = dir.path();
    let git = init_git(root);
    let catalog = root.join("actions.json");
    let valid = ACTIONS.replace("heavy", "haevy");
    fs::write(&catalog, &valid).unwrap();
    git(&["add", "."]);
    commit_fixture(&git, "base");
    fs::write(&catalog, ACTIONS.replace("jump_heavy", "sprint")).unwrap();
    git(&["add", "actions.json"]);
    fs::write(&catalog, &valid).unwrap();
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
    let ds = hits(root, &["--staged"]);
    assert_eq!(ds.len(), 2, "{ds:?}");
    assert_eq!(ds[0]["location"]["path"], "bindings.toml");
    assert_eq!(ds[1]["location"]["path"], "player.py");
    assert!(ds.iter().all(|d| d["rule_id"] == "identifiers/unknown"));
    git(&["rm", "-f", "actions.json"]);
    fs::write(&catalog, &valid).unwrap();
    let missing = hits(root, &["--staged"]);
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0]["rule_id"], "identifiers/incomplete");
}

#[test]
fn identifiers_separate_namespaces_and_decode_data_but_not_script_expressions() {
    let dir = catalog_project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        format!(
            r#"{CFG}
[linters.identifiers.labels]
catalog = {{path="labels.toml", records="messages", field="id"}}
references = [{{path="menu.json", records="buttons", field="label"}}]
calls = [{{path="ui.js", function="ui.translate"}}]
"#
        ),
    )
    .unwrap();
    fs::write(
        root.join("labels.toml"),
        "[[messages]]\nid='menué'\n[[messages]]\nid='jump_haevy'\n",
    )
    .unwrap();
    let menu = r#"{"buttons":[{"label":"menu\u00e9"},{"label":"da\u0073h"}]}"#;
    fs::write(root.join("menu.json"), menu).unwrap();
    fs::write(
        root.join("ui.js"),
        r"ui.translate('dash');
ui.translate('menué');
ui.translate(`computed${n}`);
ui.translate('da\x73h');
ui.translate(other);
function preview(ui) { ui.translate('dash'); }
other.ui.translate('dash');
",
    )
    .unwrap();
    let ds = hits(root, &["labels.toml"]);
    assert_eq!(ds.len(), 2, "{ds:?}");
    assert_eq!(ds[0]["location"]["path"], "menu.json");
    assert_eq!(
        ds[0]["location"]["span"]["start"],
        menu.find("\"da").unwrap()
    );
    assert_eq!(ds[1]["location"]["path"], "ui.js");
    assert!(ds
        .iter()
        .all(|d| d["message"].as_str().unwrap().contains("dash")));
    assert_eq!(hits(root, &[]).len(), 4);
}

#[test]
fn identifiers_reject_unsafe_paths_and_undeclared_consumer_shapes() {
    let dir = project();
    for bad in [
        CFG.replace("actions.json", "../actions.json"),
        CFG.replace("bindings.toml", "*.toml"),
        CFG.replace("input.press", "input().press"),
        CFG.replace("player.py", "player.rs"),
        CFG.replace("player.py", "player.PY"),
        CFG.replace("player.py", "player"),
        CFG.replace("player.py", "../player.js"),
        CFG.replace("player.py", "*.js"),
        CFG.replace("field =", "fields ="),
        ARRAY_CFG.replace("bindings.json", "bindings.toml"),
        ARRAY_CFG.replace("root =", "extra = true, root ="),
        ARRAY_CFG.replace("array", "unknown"),
    ] {
        fs::write(dir.path().join("lintpile.toml"), bad).unwrap();
        run(dir.path(), &["rules"], 2);
    }
}

#[test]
fn identifiers_staged_consumer_uses_index_catalog_not_working_copy() {
    let dir = catalog_project();
    let root = dir.path();
    let git = init_git(root);
    let binding = root.join("bindings.toml");
    fs::write(&binding, "action='dash'\n").unwrap();
    git(&["add", "."]);
    commit_fixture(&git, "base");
    fs::write(&binding, "action='jump_haevy'\n").unwrap();
    git(&["add", "bindings.toml"]);
    fs::write(root.join("actions.json"), ACTIONS.replace("heavy", "haevy")).unwrap();
    let staged = hits(root, &["--staged"]);
    assert_eq!(staged.len(), 1, "{staged:?}");
    assert_eq!(staged[0]["location"]["path"], "bindings.toml");
    assert_eq!(staged[0]["rule_id"], "identifiers/unknown");
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
}

#[test]
fn identifiers_report_bad_selectors_and_keep_other_consumers() {
    let dir = catalog_project();
    let root = dir.path();
    fs::write(root.join("bindings.toml"), "field='dash'\n").unwrap();
    let ds = hits(root, &[]);
    assert_eq!(ds.len(), 2);
    assert_eq!(ds[0]["rule_id"], "identifiers/incomplete");
    assert_eq!(ds[1]["rule_id"], "identifiers/unknown");
    fs::write(
        root.join("lintpile.toml"),
        format!("{CFG}\n[linters.yaml]\nenabled=false\n"),
    )
    .unwrap();
    run(root, &["rules"], 2);
}

const ARRAY_CFG: &str = r#"[linters.identifiers.actions]
catalog = { path = "actions.json", records = { root = "array" }, field = "name" }
references = [{ path = "bindings.json", records = { root = "array" }, field = "action" }]
"#;

#[test]
fn identifiers_root_arrays_preserve_each_token_and_recheck_staged_catalogs() {
    let valid = r#"[{"name":"jump_haevy"}]"#;
    let changed = r#"[{"label":"é","n\u0061me":"jump_he\u0061vy"}]"#;
    let refs = r#"[{"nested":{"action":"ignore"},"action":"jump_h\u0061evy"},{"action":"jump_h\u0061evy"}]"#;
    let dir = project_with(&[
        ("lintpile.toml", ARRAY_CFG),
        ("actions.json", valid),
        ("bindings.json", refs),
    ]);
    let root = dir.path();
    let git = init_git(root);
    git(&["add", "."]);
    commit_fixture(&git, "base");
    let catalog = root.join("actions.json");
    fs::write(&catalog, changed).unwrap();
    let ds = hits(root, &[]);
    assert_eq!(ds.len(), 2, "{ds:?}");
    let tokens: Vec<_> = refs.match_indices(r#""jump_h\u0061evy""#).collect();
    assert_eq!(tokens.len(), ds.len());
    for (d, (start, token)) in ds.iter().zip(tokens) {
        assert_eq!(d["rule_id"], "identifiers/unknown");
        assert_eq!(d["location"]["path"], "bindings.json");
        assert_eq!(d["location"]["span"]["start"], start);
        assert_eq!(d["location"]["span"]["end"], start + token.len());
        let related = &d["related"][0]["location"];
        assert_eq!(related["path"], "actions.json");
        assert_eq!(related["span"]["start"], changed.find(r#""jump_"#).unwrap());
        assert_eq!(related["span"]["end"], changed.len() - 2);
    }
    assert_eq!(hits(root, &["actions.json"]), ds);
    git(&["add", "actions.json"]);
    fs::write(catalog, valid).unwrap();
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
    assert_eq!(hits(root, &["--staged"]), ds);
}

#[test]
fn identifiers_root_arrays_require_complete_rows_and_one_strict_document() {
    let dir = project_with(&[
        ("lintpile.toml", ARRAY_CFG),
        ("bindings.json", r#"[{"action":"dash"}]"#),
    ]);
    let root = dir.path();
    let catalog = root.join("actions.json");
    for bad in [
        r#"{"name":"dash"}"#,
        r#"[{"name":"dash"},{}]"#,
        r#"[{"name":"dash","n\u0061me":"dash"}]"#,
        r#"[{"name":null}]"#,
        "[[]]",
        "[] []",
        "[/* comment */]",
        r#"[{"name":"dash"},]"#,
    ] {
        fs::write(&catalog, bad).unwrap();
        let ds = hits(root, &[]);
        assert_eq!(ds.len(), 1, "{bad}: {ds:?}");
        assert_eq!(ds[0]["rule_id"], "identifiers/incomplete", "{bad}");
    }
    fs::write(&catalog, "[]").unwrap();
    let ds = hits(root, &[]);
    assert_eq!(ds.len(), 1);
    assert_eq!(ds[0]["rule_id"], "identifiers/unknown");
    fs::write(root.join("bindings.json"), "[]").unwrap();
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
}
