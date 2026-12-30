use std::fs;

use super::{project, rule, run, run_json};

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
    let context = || run_json(root, &["context"], 0);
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
        let context = run_json(root, &["context"], 0);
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

#[test]
fn auxiliary_writers_preserve_target_evidence_outside_the_selection() {
    let dir = project();
    let root = dir.path();
    let unity = "ProjectSettings/ProjectVersion.txt";
    let godot = "project.godot";
    let descriptor = "Game.uproject";
    let build = "Engine/Build/Build.version";
    let inputs = [
        (unity, "m_EditorVersion: 2022.3.10f1\n"),
        (godot, "config/features=PackedStringArray(\"4.3\")\n"),
        (descriptor, "{}\n"),
        (build, "{\"MajorVersion\":5,\"MinorVersion\":6}\n"),
    ];
    fs::create_dir(root.join("ProjectSettings")).unwrap();
    fs::create_dir_all(root.join("Engine/Build")).unwrap();
    for (path, text) in inputs {
        fs::write(root.join(path), text).unwrap();
    }
    fs::write(root.join("hero.py"), "pass").unwrap();
    fs::hard_link(root.join(build), root.join("alias.log")).unwrap();
    fs::write(root.join("prior.log"), "previous").unwrap();
    let configure = |sink, detect| {
        let policy = format!("[workspace]\nvcs='none'\ninclude=['*.py']\ndetect_targets={detect}\ncache_dir='.cache'\n[telemetry]\nenabled=true\njsonl_path='{sink}'\n");
        fs::write(root.join("lintpile.toml"), &policy).unwrap();
        policy
    };
    let context = || run_json(root, &["context"], 0);
    configure("events.log", true);
    let before = context();
    assert_eq!(
        before["targets"],
        serde_json::json!({"unity":"2022.3.10","godot":"4.3","unreal":"5.6.0"})
    );
    for (sink, args, name) in [
        (
            "events.log",
            vec![
                "check",
                "hero.py",
                "--output",
                unity,
                "--write-baseline",
                "new.log",
            ],
            "ProjectVersion.txt",
        ),
        (
            "events.log",
            vec![
                "check",
                "hero.py",
                "--output",
                "prior.log",
                "--write-baseline",
                "alias.log",
            ],
            "Build.version",
        ),
        (
            godot,
            vec!["check", "hero.py", "--output", "prior.log"],
            godot,
        ),
        (
            descriptor,
            vec!["fix", "hero.py", "--unsafe-fixes"],
            descriptor,
        ),
    ] {
        let cfg = configure(sink, true);
        let output = super::command(root).args(args).output().unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(2), "{error}");
        assert!(error.contains(name) && error.contains("target"), "{error}");
        assert!(!error.contains("MajorVersion"));
        for (path, text) in inputs {
            assert_eq!(fs::read_to_string(root.join(path)).unwrap(), text);
        }
        assert_eq!(fs::read_to_string(root.join("lintpile.toml")).unwrap(), cfg);
        assert_eq!(fs::read(root.join("hero.py")).unwrap(), b"pass");
        assert_eq!(fs::read(root.join("prior.log")).unwrap(), b"previous");
        assert!(!root.join("new.log").exists());
        assert!(!root.join("events.log").exists());
        assert_eq!(context(), before);
    }
    configure("events.log", true);
    run(root, &["fix", "hero.py", "--unsafe-fixes"], 0);
    assert_eq!(fs::read(root.join("hero.py")).unwrap(), b"pass\n");
    assert_eq!(context(), before);
    configure("events.log", false);
    run(
        root,
        &["check", "hero.py", "--format", "json", "--output", unity],
        0,
    );
    let report: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(unity)).unwrap()).unwrap();
    assert_eq!(report["metrics"]["files_scanned"], 1);
}

#[test]
fn staged_target_preflight_protects_the_nested_working_copy() {
    let version = "Game/ProjectSettings/ProjectVersion.txt";
    let repo = super::TestRepo::new(&[
        (
            "Game/lintpile.toml",
            b"[workspace]\nvcs='git'\ninclude=['*.py']\n".as_slice(),
        ),
        ("Game/hero.py", b"pass\n"),
        (version, b"m_EditorVersion: 2019.4.0f1\n"),
    ]);
    repo.git(&["add", "Game"]);
    repo.commit_fixture("base");
    repo.write_files(&[("Game/hero.py", b"# new\n".as_slice())]);
    repo.git(&["add", "Game/hero.py"]);
    let local = b"m_EditorVersion: 6000.0.52f1\n";
    repo.write_files(&[
        (version, local.as_slice()),
        ("Game/lintpile.toml", b"[workspace]\ndetect_targets=false\n"),
    ]);
    let root = repo.root().join("Game");
    let file = repo.root().join(version);
    let index = repo.root().join(".git/index");
    let before = fs::read(&index).unwrap();
    for present in [true, false] {
        let args = ["check", "--staged", "--format", "json"];
        assert_eq!(run_json(&root, &args, 0)["metrics"]["files_scanned"], 1);
        let output = super::command(&root)
            .args(args)
            .args(["--output", "ProjectSettings/ProjectVersion.txt"])
            .output()
            .unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(2), "{error}");
        assert!(error.contains("ProjectVersion.txt"), "{error}");
        assert_eq!(fs::read(&index).unwrap(), before);
        if present {
            assert_eq!(fs::read(&file).unwrap(), local);
            fs::remove_file(&file).unwrap();
        } else {
            assert!(!file.exists());
        }
    }
}

#[test]
fn target_inputs_follow_the_actual_unreal_search() {
    let dir = project();
    let parent = dir.path();
    let root = parent.join("Game");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\ninclude=['*.py']\n",
    )
    .unwrap();
    fs::write(root.join("case.py"), "pass\n").unwrap();
    fs::create_dir_all(parent.join("Engine/Build")).unwrap();
    let build = "../Engine/Build/Build.version";
    let version = br#"{"MajorVersion":5,"MinorVersion":4}"#;
    fs::write(root.join(build), version).unwrap();
    let descriptor = root.join("Game.uproject");
    fs::write(&descriptor, "{}").unwrap();
    let check = |path, code| {
        run(
            &root,
            &["check", "case.py", "--format", "json", "--output", path],
            code,
        )
    };
    assert_eq!(
        run_json(&root, &["context"], 0)["targets"]["unreal"],
        "5.4.0"
    );
    check(build, 2);
    assert_eq!(fs::read(root.join(build)).unwrap(), version);

    // A valid descriptor at the read limit and the same bytes plus one space
    // have different detection results but both must be protected.
    let associated = r#"{"EngineAssociation":"5.6"}"#;
    let mut padded = associated.as_bytes().to_vec();
    padded.resize(1024 * 1024, b' ');
    fs::write(&descriptor, &padded).unwrap();
    assert_eq!(run_json(&root, &["context"], 0)["targets"]["unreal"], "5.6");
    check("Game.uproject", 2);
    assert_eq!(fs::read(&descriptor).unwrap(), padded);
    padded.push(b' ');
    for invalid in [b"broken".to_vec(), padded] {
        fs::write(&descriptor, &invalid).unwrap();
        assert!(run_json(&root, &["context"], 0)["targets"]["unreal"].is_null());
        check("Game.uproject", 2);
        assert_eq!(fs::read(&descriptor).unwrap(), invalid);
    }
    fs::write(&descriptor, associated).unwrap();
    fs::write(root.join("Other.uproject"), "{}").unwrap();
    check("Game.uproject", 2);
    check("Other.uproject", 2);
    assert_eq!(fs::read_to_string(&descriptor).unwrap(), associated);
    assert_eq!(fs::read(root.join("Other.uproject")).unwrap(), b"{}");
    fs::remove_file(root.join("Other.uproject")).unwrap();

    // With a direct association the ancestor version is no longer consulted.
    check(build, 0);
    let output: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join(build)).unwrap()).unwrap();
    assert_eq!(output["metrics"]["files_scanned"], 1);
    assert_eq!(run_json(&root, &["context"], 0)["targets"]["unreal"], "5.6");
}
