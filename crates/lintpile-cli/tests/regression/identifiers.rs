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
        TECH_CFG.replace("tech.json", "tech.toml"),
        TECH_CFG.replace("unit.rows", ""),
        TECH_CFG.replace(r#"parents="teams""#, r#"parents="""#),
        TECH_CFG.replace("children=", r#"root="array", children="#),
        UNIT_CFG.replace("list", "automatic"),
        UNIT_CFG.replace("bonuses", "skill"),
        UNIT_CFG.replace("catalog = {", "catalog = { optional = true,"),
        UNIT_CFG.replace("catalog = {", "catalog = { shape = \"list\","),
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

const UNIT_CFG: &str = r#"[linters.identifiers.skills]
catalog = { path = "skills.json", records = { root = "array" }, field = "name" }
references = [
  { path = "units.json", records = { root = "array" }, field = "skill", optional = true },
  { path = "units.json", records = { root = "array" }, field = "bonuses", shape = "list", optional = true },
]
"#;

#[test]
fn identifiers_optional_lists_recheck_each_element_after_staged_removal() {
    let catalog = r#"[{"name":"dash"},{"name":"fly"}]"#;
    let units =
        r#"[{}, {"label":"é", "bonuses":["dash","fl\u0079","fly"]}, {"skill":"fly","bonuses":[]}]"#;
    let dir = project_with(&[
        ("lintpile.toml", UNIT_CFG),
        ("skills.json", catalog),
        ("units.json", units),
    ]);
    let root = dir.path();
    let git = init_git(root);
    git(&["add", "."]);
    commit_fixture(&git, "base");
    let path = root.join("skills.json");
    fs::write(&path, r#"[{"name":"dash"}]"#).unwrap();
    let ds = hits(root, &[]);
    assert_eq!(ds.len(), 3, "{ds:?}");
    let mut offsets = units.match_indices(r#""fl"#);
    for (d, token) in ds.iter().zip([r#""fl\u0079""#, r#""fly""#, r#""fly""#]) {
        let (start, _) = offsets.next().unwrap();
        assert_eq!(d["rule_id"], "identifiers/unknown");
        assert_eq!(d["location"]["path"], "units.json");
        assert_eq!(d["location"]["span"]["start"], start);
        assert_eq!(d["location"]["span"]["end"], start + token.len());
        assert!(d["message"].as_str().unwrap().contains("fly"));
    }
    assert_eq!(hits(root, &["skills.json"]), ds);
    git(&["add", "skills.json"]);
    fs::write(path, catalog).unwrap();
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
    assert_eq!(hits(root, &["--staged"]), ds);
}

#[test]
fn identifiers_bad_optional_values_discard_only_the_failed_selector() {
    let dir = project_with(&[("lintpile.toml", UNIT_CFG), ("skills.json", "[]")]);
    let root = dir.path();
    for row in [
        r#"{"bonuses":null}"#,
        r#"{"bonuses":"fly"}"#,
        r#"{"bonuses":["fly",42]}"#,
        r#"{"bonuses":[["fly"]]}"#,
        r#"{"skill":null}"#,
        r#"{"skill":["dash"]}"#,
    ] {
        let input = format!(r#"[{{"skill":"dash","bonuses":["fly"]}},{row}]"#);
        fs::write(root.join("units.json"), input).unwrap();
        let ds = hits(root, &[]);
        assert_eq!(ds.len(), 2, "{row}: {ds:?}");
        assert_eq!(ds[0]["rule_id"], "identifiers/incomplete");
        assert_eq!(ds[1]["rule_id"], "identifiers/unknown");
        let surviving = if row.contains("skill") { "fly" } else { "dash" };
        assert!(ds[1]["message"].as_str().unwrap().contains(surviving));
    }
    for bad in [r#"[{"skill":"dash","sk\u0069ll":"fly"}]"#, "[null]"] {
        fs::write(root.join("units.json"), bad).unwrap();
        let ds = hits(root, &[]);
        assert!(
            !ds.is_empty() && ds.iter().all(|d| d["rule_id"] == "identifiers/incomplete"),
            "{ds:?}"
        );
    }
}

#[test]
fn identifiers_toml_list_requires_each_field_unless_optional() {
    let cfg = r#"[linters.identifiers.skills]
catalog = { path="skills.json", records={root="array"}, field="name" }
references = [{path="units.toml", records="units", field="bonuses", shape="list"}]
"#;
    let dir = project_with(&[("lintpile.toml", cfg), ("skills.json", "[]")]);
    let root = dir.path();
    let path = root.join("units.toml");
    let data = "[[units]]\nbonuses=['fly']\n[[units]]\n";
    for bad in [
        data,
        "[[units]]\nbonuses=['fly', false]",
        "[[units]]\nbonuses='fly'",
    ] {
        fs::write(&path, bad).unwrap();
        let ds = hits(root, &[]);
        assert_eq!(ds.len(), 1, "{ds:?}");
        assert_eq!(ds[0]["rule_id"], "identifiers/incomplete");
    }
    fs::write(
        root.join("lintpile.toml"),
        cfg.replace("shape=", "optional=true, shape="),
    )
    .unwrap();
    fs::write(&path, data).unwrap();
    let ds = hits(root, &[]);
    assert_eq!(ds.len(), 1, "{ds:?}");
    assert_eq!(ds[0]["rule_id"], "identifiers/unknown");
    let start = data.find("'fly'").unwrap();
    assert_eq!(ds[0]["location"]["span"]["start"], start);
    assert_eq!(ds[0]["location"]["span"]["end"], start + 5);
    fs::write(&path, "other=[]").unwrap();
    assert_eq!(hits(root, &[])[0]["rule_id"], "identifiers/incomplete");
}

const TECH_CFG: &str = r#"[linters.identifiers.tech]
catalog = { path="tech.json", records={children="techs"}, field="name" }
references = [{path="teams.json", records={parents="teams", children="unit.rows"}, field="needs", shape="list", optional=true}]
"#;

#[test]
fn identifiers_nested_arrays_keep_original_tokens_across_staged_parent_changes() {
    let catalog = r#"[{"techs":[{"name":"mining"}]},{"techs":[{"name":"navigation"}]}]"#;
    let changed =
        r#"[{"techs":[{"name":"mining"}]},{"note":"é","te\u0063hs":[{"name":"navgiati\u006fn"}]}]"#;
    let teams = r#"{"teams":[{"unit.rows":[{}, {"needs":["mining","navigation"]}]},{"unit.rows":[]},{"unit":{"rows":[{"needs":["decoy"]}]},"unit.rows":[{"needs":["navigation"]}]}]}"#;
    let dir = project_with(&[
        ("lintpile.toml", TECH_CFG),
        ("tech.json", catalog),
        ("teams.json", teams),
    ]);
    let root = dir.path();
    let git = init_git(root);
    git(&["add", "."]);
    commit_fixture(&git, "base");
    let path = root.join("tech.json");
    fs::write(&path, changed).unwrap();
    let ds = hits(root, &[]);
    assert_eq!(ds.len(), 2, "{ds:?}");
    let mut tokens = teams.match_indices(r#""navigation""#);
    let declaration = r#""navgiati\u006fn""#;
    let offset = changed.find(declaration).unwrap();
    for d in &ds {
        let (start, token) = tokens.next().unwrap();
        assert_eq!(d["rule_id"], "identifiers/unknown");
        assert_eq!(d["location"]["path"], "teams.json");
        assert_eq!(d["location"]["span"]["start"], start);
        assert_eq!(d["location"]["span"]["end"], start + token.len());
        let related = &d["related"][0]["location"];
        assert_eq!(related["path"], "tech.json");
        assert_eq!(related["span"]["start"], offset);
        assert_eq!(related["span"]["end"], offset + declaration.len());
    }
    assert_eq!(hits(root, &["tech.json"]), ds);
    git(&["add", "tech.json"]);
    fs::write(path, catalog).unwrap();
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
    assert_eq!(hits(root, &["--staged"]), ds);
}

#[test]
fn identifiers_nested_arrays_distinguish_empty_from_incomplete_inventories() {
    let teams = r#"{"teams":[{"unit.rows":[{"needs":["mining"]}]}]}"#;
    let dir = project_with(&[("lintpile.toml", TECH_CFG), ("teams.json", teams)]);
    let root = dir.path();
    let path = root.join("tech.json");
    for bad in [
        "null",
        "{}",
        r#"{"techs":null}"#,
        r#"{"techs":{}}"#,
        r#"{"techs":[{}]}"#,
        r#"{"techs":[],"te\u0063hs":[]}"#,
        r#"{"techs":[{"name":"sailing"}]}"#,
    ] {
        let text = format!(r#"[{{"techs":[{{"name":"sailing"}}]}},{bad}]"#);
        fs::write(&path, text).unwrap();
        let ds = hits(root, &[]);
        assert_eq!(ds.len(), 1, "{bad}: {ds:?}");
        assert_eq!(ds[0]["rule_id"], "identifiers/incomplete", "{bad}");
        assert_eq!(ds[0]["location"]["path"], "tech.json");
    }
    for empty in ["[]", r#"[{"techs":[]}]"#] {
        fs::write(&path, empty).unwrap();
        let ds = hits(root, &[]);
        assert_eq!(ds.len(), 1);
        assert_eq!(ds[0]["rule_id"], "identifiers/unknown");
    }
    for bad in [
        r#"{"teams":[{"unit.rows":[{"needs":["mining"]}]},{}]}"#,
        r#"{"units":[]}"#,
    ] {
        fs::write(root.join("teams.json"), bad).unwrap();
        let ds = hits(root, &[]);
        assert_eq!(ds.len(), 1);
        assert_eq!(ds[0]["rule_id"], "identifiers/incomplete");
        assert_eq!(ds[0]["location"]["path"], "teams.json");
    }
}

#[test]
fn identifiers_require_the_catalog_if_either_output_is_active() {
    let dir = catalog_project();
    let root = dir.path();
    let git = init_git(root);
    fs::write(root.join("actions.json"), b"\x81\n").unwrap();
    git(&["add", "."]);
    commit_fixture(&git, "base");
    fs::write(root.join("player.py"), "input.press('jump')\n").unwrap();
    git(&["add", "player.py"]);
    for (unknown, incomplete, required) in [
        ("off", "off", false),
        ("hint", "off", true),
        ("off", "warning", true),
    ] {
        let config = format!(
            r#"[rules]
"identifiers/unknown" = "{unknown}"
"identifiers/incomplete" = "{incomplete}"
{CFG}
"#
        );
        fs::write(root.join("lintpile.toml"), config).unwrap();
        git(&["add", "lintpile.toml"]);
        for scope in ["player.py", "--staged"] {
            let args = ["check", "--require-source", "--format", "json", scope];
            let output = run(root, &args, i32::from(required));
            let report: Value = serde_json::from_str(&output).unwrap();
            assert_eq!(
                report["metrics"]["source_coverage"]["invalid_utf8"],
                usize::from(required)
            );
        }
    }
}
