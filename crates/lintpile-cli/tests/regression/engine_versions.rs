use std::fs;

use serde_json::Value;

use super::{project, rule, run};

#[test]
fn inferred_engine_changes_invalidate_cached_rule_gates() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("sample.cpp"), "#include \"Engine.h\"\n").unwrap();
    let reports_include = || {
        run(root, &["check", "sample.cpp", "--format", "agent"], 0)
            .contains("unreal/cpp-include-engine-h")
    };
    assert!(!reports_include());
    let descriptor = root.join("Game.uproject");
    fs::write(&descriptor, r#"{"EngineAssociation":"5.5"}"#).unwrap();
    assert!(reports_include());
    assert!(reports_include());
    fs::write(&descriptor, r#"{"EngineAssociation":"4.27"}"#).unwrap();
    assert!(!reports_include());
}

#[test]
fn engine_versions_require_unambiguous_evidence() {
    let dir = project();
    let root = dir.path();
    let context = || serde_json::from_str::<Value>(&run(root, &["context"], 0)).expect("context");
    fs::create_dir_all(root.join("Engine/Build")).unwrap();
    fs::write(
        root.join("Engine/Build/Build.version"),
        r#"{"MajorVersion":5,"MinorVersion":7,"PatchVersion":1}"#,
    )
    .unwrap();
    fs::write(root.join("Game.uproject"), "{}").unwrap();
    assert_eq!(context()["targets"]["unreal"], "5.7.1");
    for descriptor in [r#"{"EngineAssociation":"{custom}"}"#, "broken"] {
        fs::write(root.join("Game.uproject"), descriptor).unwrap();
        assert!(context()["targets"]["unreal"].is_null());
    }
    fs::write(
        root.join("Other.uproject"),
        r#"{"EngineAssociation":"5.3"}"#,
    )
    .unwrap();
    assert!(context()["targets"]["unreal"].is_null());
    fs::create_dir(root.join("ProjectSettings")).unwrap();
    fs::write(
        root.join("ProjectSettings/ProjectVersion.txt"),
        "m_EditorVersion: 6000.0.52f1\n",
    )
    .unwrap();
    fs::write(
        root.join("project.godot"),
        "config_version=5\nconfig/features=PackedStringArray(\"4.7\", \"GL Compatibility\")\n",
    )
    .unwrap();
    assert_eq!(
        context()["targets"],
        serde_json::json!({"unity":"6000.0.52","godot":"4.7"})
    );
}

#[test]
fn unity_editor_versions_gate_detected_and_explicit_targets_consistently() {
    let dir = project();
    let root = dir.path();
    fs::create_dir(root.join("ProjectSettings")).unwrap();
    fs::create_dir(root.join("rules")).unwrap();
    fs::write(root.join("main.py"), "report(1)\n").unwrap();
    fs::write(
        root.join("rules/version.yaml"),
        rule("legacy", "report($A)", "pass") + "  requires: { unity: '<2020.2' }\n",
    )
    .unwrap();
    let descriptor = root.join("ProjectSettings/ProjectVersion.txt");
    let config = root.join("lintpile.toml");
    let check = |expected| {
        let result = run(root, &["check", "--format", "agent", "main.py"], 0);
        assert_eq!(result.contains("test/legacy"), expected);
    };
    fs::write(&descriptor, "m_EditorVersion: 2022.3.5f1\n").unwrap();
    check(false);
    fs::write(&config, "[targets]\nUnity='2022.3.5f1'\n").unwrap();
    check(false);
    fs::write(&config, "[targets]\nUnity='2019.4.0f1'\n").unwrap();
    check(true);
    fs::write(&descriptor, "m_EditorVersion: 2019.4.0f1\n").unwrap();
    fs::write(&config, "[targets]\nUnity='2019.4.0fgarbage'\n").unwrap();
    check(false);
    fs::write(&config, "").unwrap();
    fs::write(&descriptor, "m_EditorVersion: 2019.4.0fgarbage\n").unwrap();
    check(false);
    fs::write(&descriptor, "m_EditorVersion: 2019.4.0f1\n").unwrap();
    check(true);
}

#[test]
fn target_layers_keep_the_winning_spelling_and_reject_ambiguous_siblings() {
    let dir = project();
    let root = dir.path();
    let policy = root.join("lintpile.toml");
    let parent = root.join("base.toml");
    fs::write(&parent, "[targets]\nUnreal='4.27'\n").unwrap();
    fs::write(&policy, "extends=['preset:unreal-5','base.toml']\n").unwrap();
    let targets = || {
        let context: Value = serde_json::from_str(&run(root, &["context"], 0)).unwrap();
        context["targets"].clone()
    };
    assert_eq!(targets(), serde_json::json!({"cpp":"20","Unreal":"4.27"}));
    fs::write(&policy, "extends=['base.toml','preset:unreal-5']\n").unwrap();
    assert_eq!(targets(), serde_json::json!({"cpp":"20","unreal":"5.5"}));
    fs::write(&parent, "[targets]\nUnreal='4.27'\nunreal='5.5'\n").unwrap();
    let output = super::command(root).arg("context").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let error = String::from_utf8(output.stderr).unwrap();
    for detail in ["base.toml", "[targets]", "Unreal", "unreal"] {
        assert!(error.contains(detail), "{error}");
    }
}
