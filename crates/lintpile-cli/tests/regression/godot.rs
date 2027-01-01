use super::{
    commit_fixture, fs, init_git, project_with, run_json, shadow_diagnostics, Path, TempDir, Value,
};

const RULE: &str = "godot/missing-signal-handler";
const SCENE: &str = r#"[gd_scene load_steps=2 format=3]
[ext_resource type="Script" path="res://receiver.gd" id="1"]
[node name="Menu" type="Control"]
script = ExtResource("1")
[node name="Pause" type="Button" parent="."]
text = "Café
[connection signal=\"pressed\" from=\"Pause\" to=\".\" method=\"_on_fake\"]"
[connection signal="pressed" from="Pause" to="." method="_on_pause_pressed"]
[connection signal="toggled" from="Pause" to="." method="_on_pause_toggled"]
[connection signal="pressed" from="Pause" to="." method="hide"]
"#;
const SCRIPT: &str = "extends Control\nfunc _on_pause_toggled(on):\n    visible = on\n";
const HANDLER: &str = "func _on_pause_pressed():\n    hide()\n";

fn godot_project() -> TempDir {
    project_with(&[
        (
            "project.godot",
            "config_version=5\nconfig/features=PackedStringArray(\"4.3\")\n",
        ),
        ("menu.tscn", SCENE),
        ("receiver.gd", SCRIPT),
        ("unrelated.gd", &format!("extends Control\n{HANDLER}")),
    ])
}

#[track_caller]
fn findings(root: &Path, args: &[&str]) -> Vec<Value> {
    shadow_diagnostics(root, args)
        .into_iter()
        .filter(|d| d["rule_id"] == RULE)
        .collect()
}

#[test]
fn godot_does_not_require_yaml_rules() {
    let dir = godot_project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[linters.yaml]\nenabled = false\n",
    )
    .unwrap();
    assert_eq!(findings(root, &["--no-cache"]).len(), 1);
    fs::write(root.join("receiver.gd"), format!("{SCRIPT}{HANDLER}")).unwrap();
    assert_eq!(findings(root, &["--no-cache"]), Vec::<Value>::new());
}

#[test]
fn godot_stale_binding_tracks_the_receiver_across_scopes() {
    let dir = godot_project();
    let root = dir.path();
    let hits = findings(root, &["--no-cache"]);
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert_eq!(hit["confidence"], "medium");
    assert_eq!(hit["severity"], "warning");
    assert_eq!(hit["location"]["path"], "menu.tscn");
    let start = SCENE.find("_on_pause_pressed").unwrap();
    assert_eq!(
        hit["location"]["span"],
        serde_json::json!({"start":start,"end":start+"_on_pause_pressed".len()})
    );
    assert_eq!(hit["related"][0]["location"]["path"], "receiver.gd");
    assert!(hit["fix"].is_null());
    for args in [&[][..], &[], &["receiver.gd"], &["menu.tscn"]] {
        assert_eq!(findings(root, args), hits);
    }
    let receiver = root.join("receiver.gd");
    fs::write(&receiver, format!("{SCRIPT}{HANDLER}")).unwrap();
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
    // A comment can hide a stale handler under this deliberately lexical check.
    fs::write(
        &receiver,
        format!("{SCRIPT}# _on_pause_pressed was removed\n"),
    )
    .unwrap();
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
    fs::write(&receiver, format!("{SCRIPT}{HANDLER}")).unwrap();
    let git = init_git(root);
    git(&[
        "add",
        "lintpile.toml",
        "project.godot",
        "receiver.gd",
        "menu.tscn",
    ]);
    commit_fixture(&git, "base");
    fs::write(
        &receiver,
        format!("{SCRIPT}{HANDLER}").replace("pause_pressed", "pause_clicked"),
    )
    .unwrap();
    git(&["add", "receiver.gd"]);
    fs::write(&receiver, format!("{SCRIPT}{HANDLER}")).unwrap();
    assert_eq!(findings(root, &["--staged"]), hits);
    assert_eq!(findings(root, &[]), Vec::<Value>::new());

    // The staged script blob stays fixed. Its identity alone cannot key the
    // workspace result when the scene connection changes and changes back.
    let scene = root.join("menu.tscn");
    fs::write(&scene, SCENE.replace("pause_pressed", "pause_clicked")).unwrap();
    git(&["add", "menu.tscn"]);
    fs::write(&scene, SCENE).unwrap();
    assert_eq!(findings(root, &["--staged"]), Vec::<Value>::new());
    git(&["add", "menu.tscn"]);
    assert_eq!(findings(root, &["--staged"]), hits);
}

#[test]
fn godot_requires_resolved_script_and_plain_root() {
    let dir = godot_project();
    let root = dir.path();
    let scene = root.join("menu.tscn");
    let script = root.join("receiver.gd");
    for other in [
        SCENE.replace("to=\".\"", "to=\"Pause\""),
        SCENE.replace("type=\"Control\"", "instance=ExtResource(\"2\")"),
        SCENE.replace("receiver.gd", "missing.gd"),
        SCENE.replace("receiver.gd", "receiver.cs"),
        SCENE.replace("receiver.gd", "../receiver.gd"),
        SCENE.replace("method=\"_on_pause_pressed\"", "method=\"show\""),
        SCENE.replace("format=3", "format=2"),
    ] {
        fs::write(&scene, &other).unwrap();
        assert!(findings(root, &[]).is_empty(), "{other}");
    }
    fs::write(&scene, SCENE).unwrap();
    for other in [
        "extends UserMenu\n",
        "extends \"res://base.gd\"\n",
        "extends Control\nfunc _ready():\n    set_script(null)\n",
    ] {
        fs::write(&script, other).unwrap();
        assert!(findings(root, &[]).is_empty(), "{other}");
    }
    fs::write(&script, SCRIPT).unwrap();
    let with_uid = SCENE.replace("path=", "uid=\"uid://abc\" path=");
    fs::write(&scene, &with_uid).unwrap();
    let sidecar = root.join("receiver.gd.uid");
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
    fs::write(&sidecar, "uid://other\n").unwrap();
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
    fs::write(&sidecar, "uid://abc\n").unwrap();
    let full = findings(root, &[]);
    assert_eq!(full.len(), 1);
    assert_eq!(findings(root, &["receiver.gd.uid"]), full);
    fs::write(
        root.join("project.godot"),
        "config/features=PackedStringArray(\"3.5\")\n",
    )
    .unwrap();
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
}

#[test]
fn godot_skips_incomplete_inputs() {
    let dir = godot_project();
    let root = dir.path();
    let script = root.join("receiver.gd");
    for byte in [0, 255] {
        let mut bytes = SCRIPT.as_bytes().to_vec();
        bytes.push(byte);
        fs::write(&script, bytes).unwrap();
        assert_eq!(findings(root, &[]), Vec::<Value>::new());
    }
    fs::write(&script, SCRIPT).unwrap();
    fs::create_dir(root.join("nested")).unwrap();
    let nested = root.join("nested/project.godot");
    fs::write(&nested, "config_version=5\n").unwrap();
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
    fs::remove_file(&nested).unwrap();
    assert_eq!(findings(root, &[]).len(), 1);
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nexclude=['receiver.gd']\n",
    )
    .unwrap();
    assert_eq!(findings(root, &["menu.tscn"]), Vec::<Value>::new());
}

const CHILDREN: &str = r#"[gd_scene load_steps=3 format=3]
[ext_resource type="Script" path="res://receiver.gd" id="1"]
[ext_resource type="Script" path="res://child.gd" id="2"]
[node name="Menu" type="Control"]
script = ExtResource("1")
[node name="Pause" type="Button" parent="."]
[node name="Left" type="Control" parent="."]
[node name="Panel" type="Control" parent="Left"]
script = ExtResource("1")
[node name="Right" type="Control" parent="."]
[node name="Panel" type="Control" parent="Right"]
script = ExtResource("2")
[connection signal="pressed" from="Pause" to="Left/Panel" method="_on_pause_pressed"]
[connection signal="pressed" from="Pause" to="Right/Panel" method="_on_pause_pressed"]
[connection signal="toggled" from="Pause" to="Right/Panel" method="_on_pause_toggled"]
"#;

#[test]
fn godot_uses_the_full_destination_not_the_leaf_or_scene_root() {
    let dir = godot_project();
    let root = dir.path();
    let scene = root.join("menu.tscn");
    fs::write(&scene, CHILDREN).unwrap();
    fs::write(root.join("receiver.gd"), format!("{SCRIPT}{HANDLER}")).unwrap();
    fs::write(root.join("child.gd"), SCRIPT).unwrap();
    let hits = findings(root, &["--no-cache"]);
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert_eq!(hit["related"][0]["location"]["path"], "child.gd");
    assert_eq!(
        hit["location"]["span"]["start"],
        CHILDREN.rfind("_on_pause_pressed").unwrap()
    );
    assert!(hit["message"].as_str().unwrap().contains("Right/Panel"));
    assert_eq!(findings(root, &["child.gd"]), hits);
    assert_eq!(findings(root, &["receiver.gd"]), Vec::<Value>::new());
    assert_eq!(findings(root, &[]), hits);
    // Sharing the script must not collapse two distinct receivers. A root
    // without a script is still a valid origin for local NodePaths.
    let shared = CHILDREN
        .replacen("script = ExtResource(\"1\")", "", 1)
        .replace("script = ExtResource(\"1\")", "script = ExtResource(\"2\")");
    fs::write(&scene, shared).unwrap();
    let both = findings(root, &["child.gd"]);
    assert_eq!(both.len(), 2);
    assert_ne!(both[0]["fingerprint"], both[1]["fingerprint"]);
    for other in [
        CHILDREN.replace("to=\"Right/Panel\"", "to=\"Right\""),
        CHILDREN.replace("to=\"Right/Panel\"", "to=\"Panel\""),
        CHILDREN.replace(
            "name=\"Right\" type=\"Control\"",
            "name=\"Right\" instance=ExtResource(\"3\")",
        ),
        CHILDREN.replace("parent=\"Right\"", "parent=\"Left\""),
        CHILDREN.replace("script = ExtResource(\"2\")", "script = SubResource(\"2\")"),
    ] {
        fs::write(&scene, &other).unwrap();
        assert!(findings(root, &[]).is_empty(), "{other}");
    }
    fs::write(&scene, CHILDREN).unwrap();
    fs::write(root.join("child.gd"), format!("{SCRIPT}{HANDLER}")).unwrap();
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
}

#[test]
fn godot_direct_base_allows_trivia_not_other_bases() {
    let dir = godot_project();
    let root = dir.path();
    let expected = findings(root, &[]);
    assert_eq!(expected.len(), 1);
    for base in [
        "extends  Control",
        "extends\tControl",
        "extends Control # menu",
        "class_name SettingsPanel\nextends Control",
        "# menu\r\nclass_name\tPanel2D # public\r\n\r\n# base\r\nextends Control",
    ] {
        let script = SCRIPT.replace("extends Control", base);
        fs::write(root.join("receiver.gd"), &script).unwrap();
        assert_eq!(findings(root, &["receiver.gd"]), expected, "{base}");
        fs::write(root.join("receiver.gd"), format!("{script}{HANDLER}")).unwrap();
        assert_eq!(findings(root, &[]), Vec::<Value>::new());
    }
    for base in [
        "extends ControlPanel",
        "extends Control.Inner",
        "extends UserMenu # Control",
        "class_name SettingsPanel\nextends UserMenu",
        "class_name SettingsPanel\nextends Control.Inner",
        "class_name SettingsPanel\nextends Control\nfunc _ready():\n    set_script(null)",
        "class_name 2Panel\nextends Control",
        "class_name Panel.Name\nextends Control",
        "class_name Panel extra\nextends Control",
        "class_name Panel\nclass_name Other\nextends Control",
        "class_name Panel\nvar x = 1\nextends Control",
        "class_name Panel",
    ] {
        fs::write(root.join("receiver.gd"), format!("{base}\n")).unwrap();
        assert_eq!(findings(root, &[]), Vec::<Value>::new());
    }
}

#[test]
fn godot_signal_gate_uses_application_features() {
    let dir = godot_project();
    let root = dir.path();
    let hits = findings(root, &[]);
    assert_eq!(hits.len(), 1);
    let target = |settings: &str| {
        fs::write(root.join("project.godot"), settings).unwrap();
        let context = run_json(root, &["context"], 0);
        context["targets"]["godot"].clone()
    };
    let app = "[application]\nconfig/features = PackedStringArray(\"4.3\", \"Mobile\")\n";
    let other = "[addons]\nconfig/features=PackedStringArray(\"3.5\")\n";
    for settings in [format!("{other}{app}"), format!("{app}{other}")] {
        assert_eq!(target(&settings), "4.3");
        assert_eq!(findings(root, &[]), hits);
    }
    assert!(target(&other.replace("3.5", "4.3")).is_null());
    assert_eq!(findings(root, &[]), Vec::<Value>::new());

    fs::write(root.join("lintpile.toml"), "[targets]\ngodot='4.3'\n").unwrap();
    assert_eq!(target(&app.replace("4.3", "3.5")), "4.3");
    assert_eq!(findings(root, &[]), hits);
    fs::write(root.join("receiver.gd"), format!("{SCRIPT}{HANDLER}")).unwrap();
    assert_eq!(findings(root, &[]), Vec::<Value>::new());
}

#[test]
fn target_layers_agree_for_native_and_yaml_gates_on_disk_and_in_the_index() {
    let dir = godot_project();
    let root = dir.path();
    let git = init_git(root);
    fs::write(root.join("probe.py"), "report(1)\n").unwrap();
    fs::write(
        root.join("gate.yaml"),
        super::rule("v4", "report($A)", "pass") + "  requires: { godot: '>=4, <5' }\n",
    )
    .unwrap();
    let policy = root.join("lintpile.toml");
    let configure = |parent: &str, child: &str| {
        fs::write(
            root.join("base.toml"),
            format!("[targets]\nGodot='{parent}'\n"),
        )
        .unwrap();
        fs::write(
            &policy,
            format!("extends=['base.toml']\n[targets]\ngodot='{child}'\n"),
        )
        .unwrap();
    };
    let check = |scope: &[&str], expected| {
        let mut args = vec![
            "check",
            "--shadow",
            "--format",
            "json",
            "--rule",
            "gate.yaml",
        ];
        args.extend_from_slice(scope);
        let report = run_json(root, &args, 0);
        let hits = report["diagnostics"].as_array().unwrap();
        for id in [RULE, "test/v4"] {
            let count = hits.iter().filter(|hit| hit["rule_id"] == id).count();
            assert_eq!(count, expected, "{id}: {report}");
        }
    };
    configure("3.5", "4.3");
    git(&["add", "."]);
    let files = ["menu.tscn", "receiver.gd", "probe.py"];
    check(&files, 1);
    configure("4.3", "3.5");
    check(&files, 0);
    check(&["--staged"], 1);
}

#[test]
fn staged_output_guard_includes_unchanged_scene_even_without_a_finding() {
    let dir = godot_project();
    let root = dir.path();
    let git = init_git(root);
    git(&[
        "add",
        "lintpile.toml",
        "project.godot",
        "menu.tscn",
        "receiver.gd",
    ]);
    commit_fixture(&git, "base");
    fs::write(root.join("receiver.gd"), format!("{SCRIPT}{HANDLER}")).unwrap();
    git(&["add", "receiver.gd"]);
    let scene = root.join("menu.tscn");
    fs::write(&scene, b"unsaved scene\n").unwrap();
    fs::hard_link(&scene, root.join("alias.json")).unwrap();
    let index = fs::read(root.join(".git/index")).unwrap();
    assert_eq!(findings(root, &["--staged"]).len(), 0);
    for (report, baseline) in [("alias.json", "other.json"), ("other.json", "menu.tscn")] {
        let result = super::command(root)
            .args([
                "check",
                "--staged",
                "--output",
                report,
                "--write-baseline",
                baseline,
            ])
            .output()
            .unwrap();
        let err = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(2), "{err}");
        assert!(
            err.contains("menu.tscn") && !err.contains("Wrote baseline"),
            "{err}"
        );
        assert!(!root.join("other.json").exists());
        assert_eq!(fs::read(&scene).unwrap(), b"unsaved scene\n");
        assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
    }
}

#[test]
fn nested_project_is_not_a_repaired_handler() {
    let dir = godot_project();
    let root = dir.path();
    let outside = super::tempdir().unwrap();
    let baseline = outside.path().join("saved.json");
    let save = [
        "check",
        "--shadow",
        "--format",
        "json",
        "--write-baseline",
        baseline.to_str().unwrap(),
    ];
    let original = run_json(root, &save, 0);
    assert_eq!(original["diagnostics"][0]["rule_id"], RULE);
    let saved = fs::read(&baseline).unwrap();

    fs::create_dir(root.join("Demo")).unwrap();
    let marker = root.join("Demo/project.godot");
    fs::write(&marker, "config_version=5\n").unwrap();
    for scope in [&[][..], &["receiver.gd"], &["Demo/project.godot"]] {
        let args = ["check", "--require-source", "--format", "json"];
        let report = run_json(root, &[&args[..], scope].concat(), 1);
        assert_eq!(
            report["metrics"]["source_coverage"]["partial_inventories"],
            1
        );
        assert_eq!(report["diagnostics"], serde_json::json!([]));
    }
    super::run(root, &save, 2);
    assert_eq!(fs::read(&baseline).unwrap(), saved);

    fs::rename(marker, root.join("Demo/game.godot")).unwrap();
    let restored = run_json(root, &save, 0);
    assert_eq!(restored["diagnostics"], original["diagnostics"]);
    fs::write(root.join("receiver.gd"), format!("{SCRIPT}{HANDLER}")).unwrap();
    let repaired = run_json(root, &save, 0);
    assert_eq!(repaired["diagnostics"], serde_json::json!([]));
    let snapshot: Value = serde_json::from_slice(&fs::read(baseline).unwrap()).unwrap();
    assert_eq!(snapshot["fingerprints"], serde_json::json!({}));
}

#[test]
fn staged_receiver_regression_uses_the_staged_project_boundary() {
    let dir = godot_project();
    let root = dir.path();
    let git = init_git(root);
    let receiver = root.join("receiver.gd");
    fs::write(&receiver, format!("{SCRIPT}{HANDLER}")).unwrap();
    git(&[
        "add",
        "lintpile.toml",
        "project.godot",
        "menu.tscn",
        "receiver.gd",
    ]);
    commit_fixture(&git, "working signal");
    fs::write(&receiver, SCRIPT).unwrap();
    fs::create_dir(root.join("Demo")).unwrap();
    let marker = root.join("Demo/project.godot");
    fs::write(&marker, "config_version=5\n").unwrap();
    git(&["add", "receiver.gd", "Demo/project.godot"]);
    fs::remove_file(marker).unwrap();
    assert_eq!(findings(root, &[]).len(), 1);
    let report = run_json(
        root,
        &["check", "--staged", "--require-source", "--format", "json"],
        1,
    );
    assert_eq!(
        report["metrics"]["source_coverage"]["partial_inventories"],
        1
    );
    assert_eq!(report["diagnostics"], serde_json::json!([]));
}
