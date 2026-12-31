use super::{
    command, commit_fixture, fs, init_git, project, project_with, run_json, shadow_diagnostics,
    Path, TempDir, Value,
};

const CONFIG: &str = r#"[linters.state_keys.quest]
sources = ["quest.py", "dialogue.js", "providers.py"]
writers = ["set_flag", "clear_flag"]
readers = ["has_flag"]
"#;
const WRITE: &str = "set_flag('harbor_repaired', True)\n";
const READ: &str = "// café\nhas_flag(\"harbour_repaired\");\n";

fn quest_project() -> TempDir {
    project_with(&[
        ("lintpile.toml", CONFIG),
        ("quest.py", WRITE),
        ("dialogue.js", READ),
        ("providers.py", "# external providers\n"),
    ])
}

#[track_caller]
fn hits(root: &Path, args: &[&str]) -> Vec<Value> {
    shadow_diagnostics(root, args)
        .into_iter()
        .filter(|d| d["rule_id"] == "state-keys/possible-typo")
        .collect()
}

#[test]
fn state_keys_join_the_declared_inventory_even_in_scoped_and_staged_checks() {
    let dir = quest_project();
    let root = dir.path();
    let full = hits(root, &["--no-cache"]);
    assert_eq!(full.len(), 1);
    let d = &full[0];
    assert_eq!(d["location"]["path"], "dialogue.js");
    assert_eq!(
        d["location"]["span"]["start"],
        READ.find("harbour").unwrap()
    );
    assert_eq!(d["related"][0]["location"]["path"], "quest.py");
    assert_eq!(
        d["related"][0]["location"]["span"]["start"],
        WRITE.find("harbor").unwrap()
    );
    assert_eq!(d["confidence"], "medium");
    assert!(d["fix"].is_null());
    for path in ["dialogue.js", "quest.py"] {
        assert_eq!(hits(root, &[path]), full);
    }
    assert_eq!(hits(root, &["providers.py"]), Vec::<Value>::new());
    let git = init_git(root);
    git(&[
        "add",
        "lintpile.toml",
        "quest.py",
        "dialogue.js",
        "providers.py",
    ]);
    commit_fixture(&git, "fixture");
    fs::write(root.join("dialogue.js"), format!("{READ}// staged\n")).expect("write fixture");
    git(&["add", "dialogue.js"]);
    fs::write(
        root.join("providers.py"),
        "clear_flag('harbour_repaired')\n",
    )
    .expect("write fixture");
    assert_eq!(hits(root, &["dialogue.js"]), Vec::<Value>::new());
    assert_eq!(hits(root, &["--staged"]), full);
    // The snapshot directory inherits no selection policy from its host.
    let scratch = super::tempdir().unwrap();
    fs::write(scratch.path().join(".ignore"), "quest.py\n").unwrap();
    let output = command(root)
        .env("TMPDIR", scratch.path())
        .env("TMP", scratch.path())
        .env("TEMP", scratch.path())
        .args(["check", "--staged", "--shadow", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["diagnostics"], Value::Array(full));
    git(&["add", "providers.py"]);
    assert_eq!(hits(root, &["--staged"]), Vec::<Value>::new());
}

#[test]
fn incomplete_graph_preserves_findings_from_an_independent_namespace() {
    let dir = quest_project();
    let root = dir.path();
    let expected = hits(root, &[]);
    assert_eq!(expected.len(), 1);
    let extra = r#"
[linters.state_keys.inventory]
sources = ["invalid.py", "binary.py", "dialogue.js"]
writers = ["give"]
readers = ["has_item"]
"#;
    fs::write(root.join("lintpile.toml"), format!("{CONFIG}{extra}")).unwrap();
    fs::write(root.join("invalid.py"), b"#\xff\n").unwrap();
    fs::write(root.join("binary.py"), b"#\0\n").unwrap();
    let report = run_json(
        root,
        &["check", "dialogue.js", "--shadow", "--format", "json"],
        0,
    );
    let metrics = &report["metrics"];
    assert_eq!(metrics["files_scanned"], 1);
    assert_eq!(metrics["source_coverage"]["binary"], 1);
    assert_eq!(metrics["source_coverage"]["invalid_utf8"], 1);
    assert_eq!(report["diagnostics"], Value::Array(expected));
}

#[test]
fn state_keys_do_not_guess_through_ambiguity_or_incomplete_sources() {
    let dir = quest_project();
    let root = dir.path();
    let provider = root.join("providers.py");
    for text in [
        "set_flag(name)",
        "set_flag(f'{prefix}_repaired')",
        "clear_flag('harbour_repaired')",
        "set_flag('harbour_repiared')",
        "set_flag(",
        "\0",
    ] {
        fs::write(&provider, format!("{text}\n")).expect("write fixture");
        assert_eq!(hits(root, &["dialogue.js"]), Vec::<Value>::new(), "{text}");
    }
    fs::remove_file(&provider).expect("remove provider");
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
    fs::write(
        &provider,
        "# set_flag('harbour_repaired')\nother.set_flag('harbour_repaired')\n",
    )
    .expect("write fixture");
    assert_eq!(hits(root, &[]).len(), 1);
    fs::write(
        root.join("lintpile.toml"),
        format!("{CONFIG}external_keys = ['harbour_repaired']\n"),
    )
    .expect("write fixture");
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
}

#[test]
fn state_keys_distinguish_namespaces_and_direct_calls() {
    let dir = quest_project();
    let root = dir.path();
    fs::write(
        root.join("quest.py"),
        "seen('chapter_aldro')
seen('chapter_aldor')
seen(name)
obj.seen('chapter_aldro')
# seen('chapter_aldro')
",
    )
    .expect("write fixture");
    fs::write(
        root.join("dialogue.js"),
        "unlock('chapter_aldor'); set_flag('chapter_aldro');\n",
    )
    .expect("write fixture");
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
    fs::write(
        root.join("lintpile.toml"),
        format!(
            "{CONFIG}
[linters.state_keys.badges]
sources = ['quest.py', 'dialogue.js']
readers = ['seen']
writers = ['unlock']
"
        ),
    )
    .expect("write fixture");
    let found = hits(root, &[]);
    assert_eq!(found.len(), 1);
    assert!(found[0]["message"].as_str().unwrap().contains("badges"));
}

#[test]
fn state_keys_reject_unsupported_inputs() {
    let dir = project();
    for config in [
        CONFIG.replace("quest.py", "*.py"),
        CONFIG.replace("quest.py", "../other.py"),
        CONFIG.replace("quest.py", "quest.txt"),
        CONFIG.replace("quest.py", "quest.JS"),
        CONFIG.replace("quest.py", "quest"),
        CONFIG.replace("set_flag", "obj..set_flag"),
        CONFIG.replace("set_flag", "obj[0].set_flag"),
        CONFIG.replace("set_flag", "obj().set_flag"),
        CONFIG.replace("quest.py", "providers.py"),
    ] {
        fs::write(dir.path().join("lintpile.toml"), config).expect("write fixture");
        let output = command(dir.path())
            .arg("check")
            .output()
            .expect("invoke lintpile");
        assert_eq!(output.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&output.stderr).contains("state_keys"));
    }
}

#[test]
fn state_keys_require_opt_in_and_a_unique_close_spelling() {
    let dir = quest_project();
    let root = dir.path();
    let config = root.join("lintpile.toml");
    let reader = root.join("dialogue.js");
    let writer = root.join("quest.py");
    for settings in [
        "",
        &format!("{CONFIG}\n[rules]\n'state-keys/possible-typo' = 'off'\n"),
    ] {
        fs::write(&config, settings).expect("configure project");
        assert_eq!(hits(root, &[]), Vec::<Value>::new());
    }
    fs::write(&config, CONFIG).expect("enable rule");
    fs::write(&writer, "set_flag('harbour_repaired')\n").expect("write longer key");
    fs::write(&reader, "has_flag(/* key */ 'harbor_repaired');\n").expect("read shorter key");
    assert_eq!(hits(root, &[]).len(), 1);
    for key in [
        "harbour_repaired",
        "harbour_repaired2",
        "harbour_REPAIRED",
        "other_key",
    ] {
        fs::write(&reader, format!("has_flag('{key}');\n")).expect("read distinct key");
        assert_eq!(hits(root, &[]), Vec::<Value>::new(), "{key}");
    }
}

#[test]
fn state_keys_keep_each_writer_file_in_scope_regardless_of_source_order() {
    let dir = project();
    let root = dir.path();
    let git = init_git(root);
    let write = "controls.add(\"jump_heavy\")\n";
    let exact = "controls.add(\"jump_haevy\")\n";
    let b = root.join("b.py");
    fs::write(root.join("a.py"), write.repeat(3)).unwrap();
    fs::write(root.join("r.js"), "controls.press(\"jump_haevy\");\n").unwrap();
    fs::write(root.join("other.py"), "# unrelated\n").unwrap();
    let mut reference = None;
    for writers in [r#""a.py", "b.py""#, r#""b.py", "a.py""#] {
        fs::write(
            root.join("lintpile.toml"),
            format!(
                r#"[linters.state_keys.game]
sources = [{writers}, "r.js", "other.py"]
readers = ["controls.press"]
writers = ["controls.add"]
"#
            ),
        )
        .unwrap();
        fs::write(&b, format!("{write}{exact}")).unwrap();
        git(&["add", "lintpile.toml", "a.py", "b.py", "r.js", "other.py"]);
        commit_fixture(&git, "fixture");
        fs::write(&b, write).unwrap();
        git(&["add", "b.py"]);
        let full = hits(root, &["--no-cache"]);
        assert_eq!(full.len(), 1);
        for path in ["b.py", "a.py", "r.js", "--staged"] {
            assert_eq!(hits(root, &[path]), full, "{writers}: {path}");
        }
        assert_eq!(hits(root, &["other.py"]), Vec::<Value>::new());
        assert_eq!(full, *reference.get_or_insert_with(|| full.clone()));
        let related = full[0]["related"].as_array().unwrap();
        assert_eq!(related.len(), 2);
        for (item, path) in related.iter().zip(["a.py", "b.py"]) {
            assert_eq!(item["location"]["path"], path);
            assert_eq!(
                item["location"]["span"]["start"],
                write.find("jump_heavy").unwrap()
            );
        }
        fs::write(&b, format!("{write}{exact}# restored\n")).unwrap();
        assert_eq!(hits(root, &[]), Vec::<Value>::new());
        assert_eq!(hits(root, &["--staged"]), full);
        git(&["add", "b.py"]);
        assert_eq!(hits(root, &["--staged"]), Vec::<Value>::new());
        fs::write(&b, format!("{write}controls.add(\"jump_haevyy\")\n")).unwrap();
        assert_eq!(hits(root, &[]), Vec::<Value>::new());
    }
}

#[test]
fn qualified_state_calls_require_the_entire_receiver_chain() {
    let dir = project();
    let root = dir.path();
    let config = r#"[linters.state_keys.flags]
sources = ["write.py", "read.js"]
readers = ["$session.flags.get", "this.flags.get"]
writers = ["self.flags.set", "$session.flags.set"]
"#;
    let write = "self . flags . set('harbor_repaired', True)\n";
    let read = r#"$session /* shared */ .flags.get('harbour_repaired');
this.flags.get('harbour_repaired');
other.flags.get('harbour_repaired');
other.$session.flags.get('harbour_repaired');
$session['flags'].get('harbour_repaired');
$session().flags.get('harbour_repaired');
get('harbour_repaired');
"$session.flags.set('harbour_repaired')";
// $session.flags.set('harbour_repaired')
other.flags.set('harbour_repaired');
"#;
    fs::write(root.join("lintpile.toml"), config).expect("configuration");
    fs::write(root.join("write.py"), write).expect("writer");
    fs::write(root.join("read.js"), read).expect("readers");
    let full = hits(root, &[]);
    assert_eq!(full.len(), 2);
    for (d, offset) in full
        .iter()
        .zip(read.match_indices("harbour").map(|(i, _)| i))
    {
        assert_eq!(d["location"]["span"]["start"], offset);
        assert_eq!(d["related"][0]["location"]["path"], "write.py");
    }
    assert_eq!(hits(root, &["write.py"]), full);
    for argument in ["'harbour_repaired'", "prefix + name"] {
        fs::write(
            root.join("read.js"),
            format!("{read}$session.flags.set({argument}, true);\n"),
        )
        .expect("provider");
        assert_eq!(hits(root, &["write.py"]), Vec::<Value>::new());
    }
}

#[test]
fn removing_the_only_exact_provider_affects_unchanged_reads() {
    let dir = quest_project();
    let root = dir.path();
    let expected = hits(root, &[]);
    assert_eq!(expected.len(), 1);
    let git = init_git(root);
    let provider = root.join("providers.py");
    let exact = "set_flag('harbour_repaired', True)\n";
    fs::write(&provider, exact).unwrap();
    git(&[
        "add",
        "providers.py",
        "dialogue.js",
        "quest.py",
        "lintpile.toml",
    ]);
    commit_fixture(&git, "fixture");
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
    fs::write(&provider, "# retired\n").unwrap();
    git(&["add", "providers.py"]);
    fs::write(&provider, exact).unwrap();
    assert_eq!(hits(root, &["--staged"]), expected);
    assert_eq!(hits(root, &[]), Vec::<Value>::new());
    commit_fixture(&git, "fixture");
    fs::write(&provider, "# retired\n").unwrap();
    assert_eq!(hits(root, &["--since", "HEAD~1"]), expected);
    // The same read participates in a second, unchanged namespace. Only
    // the inventory with the edited provider should report on this change.
    let second = r#"
[linters.state_keys.second]
sources=["quest.py", "dialogue.js"]
writers=["set_flag"]
readers=["has_flag"]
"#;
    fs::write(root.join("lintpile.toml"), format!("{CONFIG}{second}")).unwrap();
    fs::write(&provider, exact).unwrap();
    git(&["add", "providers.py", "lintpile.toml"]);
    commit_fixture(&git, "fixture");
    fs::write(&provider, "# retired again\n").unwrap();
    assert_eq!(hits(root, &[]).len(), 2);
    assert_eq!(hits(root, &["--changed"]), expected);
}

#[test]
fn grouped_script_apis_agree_across_inventory_and_catalog_checks() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("actions.json"),
        r#"{"actions":[{"name":"harbor_repaired"}]}"#,
    )
    .unwrap();
    fs::write(root.join("read.py"), "flags.get('harbour_repaired')\n").unwrap();
    for ext in ["py", "js"] {
        let script = format!("writer.{ext}");
        fs::write(
            root.join("lintpile.toml"),
            format!(
                r#"[linters.state_keys.quest]
sources=["read.py","{script}"]
readers=["flags.get"]
writers=["flags.set"]
[linters.identifiers.actions]
catalog={{path="actions.json", records="actions", field="name"}}
calls=[{{path="{script}", function="flags.set"}}]
"#
            ),
        )
        .unwrap();
        for (callee, matched) in [
            ("flags.set", true),
            ("(flags).set", true),
            ("((flags.set))", true),
            ("other.set", false),
            ("(flags, other).set", false),
            ("get_flags().set", false),
        ] {
            let source = format!("flags.set('harbor_repaired');\n{callee}('harbour_repaired')\n");
            fs::write(root.join(&script), source).unwrap();
            let diagnostics = shadow_diagnostics(root, &[]);
            let count = |id: &str| diagnostics.iter().filter(|d| d["rule_id"] == id).count();
            assert_eq!(
                count("state-keys/possible-typo"),
                usize::from(!matched),
                "{script}: {callee}"
            );
            assert_eq!(
                count("identifiers/unknown"),
                usize::from(matched),
                "{script}: {callee}"
            );
        }
    }
}

fn configure_key_checks(root: &Path, script: &str) {
    fs::write(
        root.join("lintpile.toml"),
        format!(
            r#"[linters.state_keys.quest]
sources=["{script}"]
readers=["flags.get"]
writers=["flags.set"]
[linters.identifiers.actions]
catalog={{path="actions.json", records="actions", field="name"}}
calls=[{{path="{script}", function="flags.get"}}]
"#
        ),
    )
    .expect("write shared key configuration");
    fs::write(
        root.join("actions.json"),
        r#"{"actions":[{"name":"harbor_repaired"}]}"#,
    )
    .expect("write action catalog");
}

#[test]
fn equivalent_api_spellings_keep_reader_spans_and_writer_coverage() {
    for (script, writer, reader) in [
        ("calls.py", "flagſ.ſet", "flags.ｇet"),
        ("calls.js", r"flag\u0073.\u{73}et", r"flags.\u0067et"),
    ] {
        let dir = project();
        let root = dir.path();
        configure_key_checks(root, script);
        for (value, missing) in [
            ("'quest_finished'", true),
            ("'harbour_repaired'", false),
            ("key", false),
        ] {
            let source = format!("flags.set('harbor_repaired');\n{writer}({value});\n{reader}('harbour_repaired');\n");
            fs::write(root.join(script), &source).unwrap();
            let hits = shadow_diagnostics(root, &[script]);
            let mut expected = vec![("identifiers/unknown", "'harbour_repaired'")];
            if missing {
                expected.push(("state-keys/possible-typo", "harbour_repaired"));
            }
            assert_eq!(hits.len(), expected.len(), "{source}: {hits:?}");
            for (hit, (rule, text)) in hits.iter().zip(expected) {
                assert_eq!(hit["rule_id"], rule);
                let start = source.rfind(text).unwrap();
                assert_eq!(
                    hit["location"]["span"],
                    serde_json::json!({"start":start,"end":start+text.len()})
                );
            }
        }
    }
}

#[test]
fn python_generators_do_not_supply_game_keys() {
    let dir = project();
    let root = dir.path();
    configure_key_checks(root, "calls.py");
    let check = |read: &str, extra: &str| {
        let source = format!("flags.set('harbor_repaired')\nflags.get({read})\n{extra}\n");
        fs::write(root.join("calls.py"), source).unwrap();
        shadow_diagnostics(root, &[])
            .iter()
            .filter(|d| matches!(d["linter"].as_str(), Some("identifiers" | "state-keys")))
            .map(|d| d["rule_id"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    let read = "'harbour_repaired'";
    assert_eq!(
        check(read, ""),
        ["identifiers/unknown", "state-keys/possible-typo"]
    );
    for arg in [
        "'harbour_repaired' for _ in ()",
        "('harbour_repaired' for _ in ())",
    ] {
        assert_eq!(check(arg, ""), Vec::<String>::new(), "{arg}");
    }
    // A computed writer makes the inventory incomplete, not the catalog.
    assert_eq!(
        check(read, "flags.set('store_ready' for _ in ())"),
        ["identifiers/unknown"]
    );
}

#[test]
fn grouped_keys_keep_catalog_tokens_and_state_content_distinct() {
    for (script, trivia) in [
        ("calls.py", "# café\n"),
        ("calls.py", "\\\n  "),
        ("calls.js", "/* café */"),
    ] {
        let dir = project();
        let root = dir.path();
        configure_key_checks(root, script);
        let check = |source: &str| {
            fs::write(root.join(script), source).unwrap();
            shadow_diagnostics(root, &[script])
                .into_iter()
                .filter(|d| matches!(d["linter"].as_str(), Some("identifiers" | "state-keys")))
                .collect::<Vec<_>>()
        };
        let source = format!("flags.set(('harbor_repaired'));\nflags.set(('quest_finished'));\n({trivia}flags).get((({trivia}'harbour_repaired')))\n");
        let hits = check(&source);
        assert_eq!(hits.len(), 2, "{script}: {hits:?}");
        let assert_span = |location: &Value, text: &str| {
            let start = source.find(text).unwrap();
            assert_eq!(location["path"], script);
            assert_eq!(location["span"]["start"], start);
            assert_eq!(location["span"]["end"], start + text.len());
        };
        for (d, owner, rule, text) in [
            (
                &hits[0],
                "identifiers",
                "identifiers/unknown",
                "'harbour_repaired'",
            ),
            (
                &hits[1],
                "state-keys",
                "state-keys/possible-typo",
                "harbour_repaired",
            ),
        ] {
            assert_eq!(d["linter"], owner);
            assert_eq!(d["rule_id"], rule);
            assert_eq!(d["confidence"], "medium");
            assert!(d["fix"].is_null());
            assert_span(&d["location"], text);
        }
        assert_span(&hits[1]["related"][0]["location"], "harbor_repaired");
        assert_eq!(
            check(&source.replace("harbour", "harbor")),
            Vec::<Value>::new()
        );
        let exact_writer = format!("({trivia}flags.set)('harbour_repaired');\n{source}");
        let remaining = check(&exact_writer);
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0]["rule_id"], "identifiers/unknown");
        let dynamic = check(&source.replace("'quest_finished'", "key"));
        assert_eq!(dynamic.len(), 1);
        assert_eq!(dynamic[0]["rule_id"], "identifiers/unknown");
    }
}

#[test]
fn state_reads_show_python_bindings_without_assuming_which_store_was_passed() {
    let config = r#"[linters.state_keys.game]
sources = ["input.py"]
writers = ["controls.add"]
readers = ["controls.press"]
"#;
    let source = "# café\r\ncontrols.add('jump_heavy')
controls.press('jump_haevy')
def preview(controlſ: Store):
    def inner():
        (controls).press('jump_haevy')
    inner()
[controls.press('jump_haevy') for controls in stores]
def changed(controls):
    controls = other
    controls.press('jump_haevy')
";
    let dir = project_with(&[("lintpile.toml", config), ("input.py", source)]);
    let root = dir.path();
    let path = root.join("input.py");
    let span = |value: &str| {
        let start = source.find(value).unwrap();
        serde_json::json!({"start":start,"end":start+value.len()})
    };
    let expected = hits(root, &["--no-cache"]);
    assert_eq!(expected.len(), 4);
    for (hit, (offset, _)) in expected.iter().zip(source.match_indices("jump_haevy")) {
        assert_eq!(hit["location"]["span"]["start"], offset);
        assert_eq!(hit["related"][0]["location"]["span"], span("jump_heavy"));
        assert_eq!(hit["confidence"], "medium");
        assert!(hit["fix"].is_null());
    }
    assert_eq!(expected[0]["related"].as_array().unwrap().len(), 1);
    assert_eq!(
        expected[1]["related"][1]["location"]["span"],
        span("controlſ")
    );
    let start = source.find("controls in stores").unwrap();
    assert_eq!(
        expected[2]["related"][1]["location"]["span"],
        serde_json::json!({"start":start,"end":start+8})
    );
    assert_eq!(expected[3]["related"].as_array().unwrap().len(), 1);

    // The same parameter can receive an unrelated store or the actual one.
    // The declaration stays the same. Calls are still selected by spelling.
    for argument in ["other", "controls"] {
        fs::write(&path, format!("{source}preview({argument})\n")).unwrap();
        assert_eq!(hits(root, &[]), expected);
    }
    for key in ["'jump_haevy'", "dynamic"] {
        fs::write(
            &path,
            format!("{source}def supply(controls):\n    controls.add({key})\n"),
        )
        .unwrap();
        assert_eq!(hits(root, &[]), Vec::<Value>::new());
    }
}
