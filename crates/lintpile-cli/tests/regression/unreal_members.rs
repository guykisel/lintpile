//! Selection must not silently depend on JSON member order or cache history.
use super::{command, fs, project, rule, run_json, tempdir, Path, Value};

#[track_caller]
fn check(root: &Path, path: &str, code: i32) -> Value {
    run_json(
        root,
        &["check", "--require-source", "--format", "json", path],
        code,
    )
}

fn ids(report: &Value) -> Vec<&str> {
    report["diagnostics"]
        .as_array()
        .expect("diagnostic list")
        .iter()
        .map(|d| d["rule_id"].as_str().expect("rule ID"))
        .collect()
}

#[test]
fn association_is_not_an_invitation_to_replace_invalid_evidence() {
    let dir = project();
    let root = dir.path();
    let up = root.join("Game.uproject");
    fs::create_dir_all(root.join("Engine/Build")).unwrap();
    fs::write(
        root.join("Probe.hpp"),
        "#include \"Engine.h\"\nusing namespace Studio;\n",
    )
    .unwrap();
    for major in [4, 5] {
        fs::write(
            root.join("Engine/Build/Build.version"),
            format!(r#"{{"MajorVersion":{major},"MinorVersion":5}}"#),
        )
        .unwrap();
        for doc in ["{}", r#"{"EngineAssociation":""}"#] {
            fs::write(&up, doc).unwrap();
            assert_eq!(
                run_json(root, &["context"], 0)["targets"]["unreal"],
                format!("{major}.5.0")
            );
        }
        for doc in [
            r#"{"EngineAssociation":5.5}"#,
            r#"{"EngineAssociation":null}"#,
            r#"{"EngineAssociation":"5.5","EngineAssociation":"4.27"}"#,
            r#"{"EngineAssociation":"4.27","EngineAssoci\u0061tion":"5.5"}"#,
            r#"{"EngineAssociation":"5.5","EngineAssociation":"5.5"}"#,
        ] {
            fs::write(&up, doc).unwrap();
            let ctx = run_json(root, &["context"], 0);
            assert!(ctx["targets"]["unreal"].is_null());
            assert!(ctx["project"]["warnings"][0]
                .as_str()
                .unwrap()
                .contains("EngineAssociation"));
            let report = check(root, "Probe.hpp", 1);
            assert_eq!(ids(&report), [] as [&str; 0]);
            assert_eq!(
                report["metrics"]["source_coverage"]["unresolved_targets"],
                1
            );
        }
    }
    fs::write(&up,r#"{"EngineAssociation":"5.5","TargetPlatforms":[],"TargetPlatforms":["Linux"],"Other":{"EngineAssociation":"4.27"}}"#).unwrap();
    let ctx = run_json(root, &["context"], 0);
    assert_eq!(ctx["project"]["target_platforms"], serde_json::json!([]));
    assert_eq!(ctx["targets"]["unreal"], "5.5");
    let expected = [
        "unreal/cpp-include-engine-h",
        "unreal/cpp-using-namespace-header",
    ];
    for _ in 0..2 {
        assert_eq!(ids(&check(root, "Probe.hpp", 1)), expected);
    }
    fs::write(up, r#"{"EngineAssociation":"4.27"}"#).unwrap();
    assert_eq!(ids(&check(root, "Probe.hpp", 0)), [] as [&str; 0]);
}

#[test]
fn source_version_fields_are_unique_and_only_missing_patch_defaults() {
    let dir = project();
    let root = dir.path();
    fs::create_dir_all(root.join("Engine/Build")).unwrap();
    fs::write(root.join("Game.uproject"), "{}").unwrap();
    let build = root.join("Engine/Build/Build.version");
    let complete = r#""MajorVersion":5,"MinorVersion":5,"PatchVersion":2"#;
    for field in ["MajorVersion", "MinorVersion", "PatchVersion"] {
        let extra = format!(r#""{}":0"#, field.replace('V', r"\u0056"));
        for parts in [format!("{extra},{complete}"), format!("{complete},{extra}")] {
            fs::write(&build, format!("{{{parts}}}")).unwrap();
            let ctx = run_json(root, &["context"], 0);
            assert!(ctx["targets"]["unreal"].is_null());
            assert!(ctx["project"]["warnings"][0]
                .as_str()
                .unwrap()
                .contains(field));
        }
    }
    fs::write(
        &build,
        format!(r#"{{{complete},"other":{{"PatchVersion":0}}}}"#),
    )
    .unwrap();
    assert_eq!(
        run_json(root, &["context"], 0)["targets"]["unreal"],
        "5.5.2"
    );
}

#[test]
fn target_gaps_follow_selected_consumers_and_protect_existing_baselines() {
    let dir = project();
    let root = dir.path();
    fs::create_dir_all(root.join("Engine/Build")).unwrap();
    fs::write(root.join("Game.uproject"), "{}").unwrap();
    let build = root.join("Engine/Build/Build.version");
    let version = |suffix: &str| {
        fs::write(
            &build,
            format!(r#"{{"MajorVersion":5,"MinorVersion":5{suffix}}}"#),
        )
        .unwrap();
    };
    fs::create_dir(root.join("rules")).unwrap();
    for (id, requires) in [("old", "<5.5.2"), ("new", ">=5.5.2")] {
        fs::write(
            root.join(format!("rules/{id}.yaml")),
            rule(id, "report($A)", "pass") + &format!("  requires: {{ unreal: '{requires}' }}\n"),
        )
        .unwrap();
    }
    fs::write(root.join("main.py"), "report(1)\n").unwrap();
    version("");
    assert_eq!(ids(&check(root, "main.py", 1)), ["test/old"]);
    version(r#","PatchVersion":2"#);
    assert_eq!(ids(&check(root, "main.py", 1)), ["test/new"]);
    for invalid in [
        r#","PatchVersion":null"#,
        r#","PatchVersion":-1"#,
        r#","PatchVersion":1.5"#,
        r#","PatchVersion":2,"ignored":}"#,
        r#","PatchVersion":"2""#,
        r#","PatchVersion":2,"PatchVersion":0"#,
    ] {
        version(invalid);
        let ctx = run_json(root, &["context"], 0);
        assert!(ctx["targets"]["unreal"].is_null());
        let report = check(root, "main.py", 1);
        assert_eq!(ids(&report), [] as [&str; 0]);
        let warm = check(root, "main.py", 1);
        assert_eq!(warm["metrics"]["cache_hits"], 1);
        assert_eq!(warm["metrics"]["source_coverage"]["unresolved_targets"], 1);
    }
    let outside = tempdir().unwrap();
    let baseline = outside.path().join("keep.json");
    fs::write(&baseline, b"preserve").unwrap();
    for shadow in [false, true] {
        let mut cmd = command(root);
        cmd.args(["check", "--write-baseline"]).arg(&baseline);
        if shadow {
            cmd.arg("--shadow");
        }
        let result = cmd.output().unwrap();
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("required target"));
        assert_eq!(fs::read(&baseline).unwrap(), b"preserve");
    }
    fs::write(root.join("README"), "unrelated\n").unwrap();
    check(root, "README", 0);
    let config = root.join("lintpile.toml");
    let original = fs::read_to_string(&config).unwrap();
    fs::write(&config, format!("{original}[targets]\nUnreal='5.5.2'\n")).unwrap();
    let explicit = check(root, "main.py", 1);
    assert_eq!(ids(&explicit), ["test/new"]);
    assert!(explicit["metrics"]["source_coverage"]["unresolved_targets"].is_null());
    fs::write(&config, original).unwrap();
    fs::write(
        root.join("Game.uproject"),
        r#"{"EngineAssociation":"5.5.1"}"#,
    )
    .unwrap();
    assert_eq!(ids(&check(root, "main.py", 1)), ["test/old"]);
}

#[test]
fn demand_follows_language_path_policy_and_other_requirements() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("Game.uproject"), r#"{"EngineAssociation":false}"#).unwrap();
    fs::create_dir(root.join("rules")).unwrap();
    let gated = root.join("rules/only.yaml");
    fs::write(
        &gated,
        rule("only", "report($A)", "pass")
            .replace("language: Python", "language: Python\nfiles: ['entry']")
            + "  requires: { unreal: '>=5', python: '>=3' }\n",
    )
    .unwrap();
    let script = "#!/usr/bin/env python3\nreport(1)\n";
    fs::write(root.join("entry"), script).unwrap();
    fs::write(root.join("other.py"), script).unwrap();
    let r = check(root, "entry", 1);
    assert_eq!(r["metrics"]["source_coverage"]["unresolved_targets"], 1);
    check(root, "other.py", 0);
    for skip in ["[rules]\n'test/only'='off'\n", "[targets]\npython='2.7'\n"] {
        fs::write(root.join("lintpile.toml"), skip).unwrap();
        check(root, "entry", 0);
    }
}

#[cfg(feature = "unreal")]
#[test]
fn validation_coverage_needs_complete_unambiguous_evidence() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("lintpile.toml"), "[workspace]\nvcs='none'\n").unwrap();
    let path = "batch.unreal-validation.json";
    let sample = include_str!("../../../../docs/unreal-validation.md")
        .split_once("```json")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let scan = |body: &str, code| {
        fs::write(root.join(path), body).unwrap();
        check(root, path, code)
    };
    let report = scan(sample, 1);
    assert_eq!(ids(&report), ["unreal/validation-omission"]);
    assert_eq!(scan(sample, 1)["diagnostics"], report["diagnostics"]);
    let duplicate = sample.replacen("\"version\": 1,", "\"version\": 1, \"version\": 1,", 1);
    for text in [duplicate.as_str(), "{\n"] {
        assert_eq!(ids(&scan(text, 1)), ["unreal/validation-evidence-invalid"]);
    }
    assert_eq!(
        ids(&scan(&sample.replace("enumerated", "passed"), 0)),
        Vec::<&str>::new()
    );
}

#[cfg(feature = "unreal")]
#[test]
fn cook_selection_compares_identities_and_preserves_both_budget_witnesses() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\ncache_dir='.cache'\n",
    )
    .unwrap();
    let path = "run.unreal-cook-selection.json";
    let sample = include_str!("../../../../docs/unreal-cook-selection.md")
        .split_once("```json")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let scan = |body: &str, code| {
        fs::write(root.join(path), body).unwrap();
        check(root, path, code)
    };
    let first = scan(sample, 1);
    assert_eq!(ids(&first), ["unreal/cook-selection-expansion"; 2]);
    let messages = first["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["message"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert!(messages
        .iter()
        .any(|m| m.contains("root /Game/Arena from DirectoriesToAlwaysCook:Tools/Maps")));
    assert!(messages
        .iter()
        .any(|m| m.contains("/Game/Arena → SoftDependency → /Tools/Grid")));
    assert_eq!(scan(sample, 1)["diagnostics"], first["diagnostics"]);
    let mut report: Value = serde_json::from_str(sample).unwrap();
    report["allowed"] = report["actual"].clone();
    assert_eq!(ids(&scan(&format!("{report}\n"), 0)), Vec::<&str>::new());
    for invalid in [
        "{\n".to_owned(),
        sample.replacen("\"version\": 1,", "\"version\": 1, \"version\": 1,", 1),
    ] {
        assert_eq!(ids(&scan(&invalid, 1)), ["unreal/cook-selection-invalid"]);
    }
    assert_eq!(scan(sample, 1)["diagnostics"], first["diagnostics"]);
}

#[cfg(feature = "unreal")]
#[test]
fn native_cook_preview_is_distinct_from_complete_selection() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\ncache_dir='.cache'\n",
    )
    .unwrap();
    let path = "run.unreal-cook-preview.json";
    let sample = include_str!("../../../../docs/unreal-cook-preview.md")
        .split_once("```json")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let scan = |body: &str, code| {
        fs::write(root.join(path), body).unwrap();
        check(root, path, code)
    };
    let result = scan(sample, 1);
    assert_eq!(ids(&result), ["unreal/cook-selection-expansion"]);
    assert_eq!(result["diagnostics"][0]["message"], "CookList preview: Selected package /Tools/Grid exceeds cook budget: CommandLinePackage → /Game/Arena → HardDependency → /Tools/Grid");
    assert_eq!(scan(sample, 1)["diagnostics"], result["diagnostics"]);
    let mut report: Value = serde_json::from_str(sample).unwrap();
    report["allowed"]["selected"] = serde_json::json!(["/Game/Arena", "/Tools/Grid"]);
    assert_eq!(ids(&scan(&format!("{report}\n"), 0)), Vec::<&str>::new());
    // UE can print this same kind with or without a package parent.
    report["rows"][1]["instigator"] = Value::from("/Game/Arena -> StartupSoftObjectPath");
    assert_eq!(ids(&scan(&format!("{report}\n"), 0)), Vec::<&str>::new());
    report["rows"][1]["instigator"] = Value::from("StartupSoftObjectPath");
    let extra_root = scan(&format!("{report}\n"), 1);
    assert_eq!(ids(&extra_root), ["unreal/cook-selection-expansion"]);
    assert_eq!(
        extra_root["diagnostics"][0]["message"],
        "CookList preview: Unexpected cook root /Tools/Grid from StartupSoftObjectPath"
    );
    for reason in [
        "Unknown",
        "Unsolicited",
        "<NoReferencer> -> Unsolicited",
        "/Game/Arena -> AssetManagerModifyCook",
        "/Missing/X -> HardDependency",
        "/Tools/Grid -> SoftDependency",
        "CommandLinePackage",
    ] {
        assert_eq!(
            ids(&scan(
                &sample.replace("/Game/Arena -> HardDependency", reason),
                1
            )),
            ["unreal/cook-selection-invalid"]
        );
    }
    let full = "run.unreal-cook-selection.json";
    fs::write(root.join(full), sample).unwrap();
    assert_eq!(
        ids(&check(root, full, 1)),
        ["unreal/cook-selection-invalid"]
    );
}

#[test]
fn cook_preview_preserves_literal_plus_in_budget_and_route() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\nvcs='none'\ncache_dir='.cache'\n",
    )
    .unwrap();
    let path = "literal.unreal-cook-preview.json";
    let scope = serde_json::json!({"engine":"5.9.0-1", "revision":"r1", "target":"Windows", "invocation":"Probe:normal:/Game/Arena"});
    let mut report = serde_json::json!({
        "version": 1, "capture": "0123456789abcdef0123456789abcdef",
        "planned": scope, "observed": scope,
        "allowed": {
            "roots": [{"package":"/Game/Arena", "source":"CommandLinePackage"}],
            "selected": ["/Game/Arena", "/Game/Example++", "/Game/Child+1"]
        },
        "rows": [
            {"package":"/Game/Arena", "instigator":"CommandLinePackage"},
            {"package":"/Game/Example++", "instigator":"/Game/Arena -> HardDependency"},
            {"package":"/Game/Child+1", "instigator":"/Game/Example++ -> Unsolicited"}
        ]
    });
    let scan = |s: &Value, code| {
        fs::write(root.join(path), format!("{s}\n")).unwrap();
        check(root, path, code)
    };
    assert_eq!(ids(&scan(&report, 0)), Vec::<&str>::new());
    let mut manager = report.clone();
    manager["rows"][1]["instigator"] = Value::from("AssetManagerModifyCook");
    let missing_root = scan(&manager, 1);
    assert_eq!(ids(&missing_root), ["unreal/cook-selection-expansion"]);
    assert_eq!(
        missing_root["diagnostics"][0]["message"],
        "CookList preview: Unexpected cook root /Game/Example++ from AssetManagerModifyCook"
    );
    manager["allowed"]["roots"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"package":"/Game/Example++", "source":"AssetManagerModifyCook"}));
    assert_eq!(ids(&scan(&manager, 0)), Vec::<&str>::new());
    report["allowed"]["selected"][2] = Value::from("/Game/Child+2");
    let swapped = scan(&report, 1);
    assert_eq!(ids(&swapped), ["unreal/cook-selection-expansion"]);
    assert_eq!(swapped["diagnostics"][0]["message"], "CookList preview: Selected package /Game/Child+1 exceeds cook budget: CommandLinePackage → /Game/Arena → HardDependency → /Game/Example++ → Unsolicited → /Game/Child+1");
    for (old, new) in [
        ("/Game/Arena", "/Game/Arena++"),
        ("/Game/Example++", "/Game/Example+/Other"),
        ("/Game/Example++", "/Game/+Example"),
        ("/Game/Example++", "/Game/Example+.Other"),
        ("/Game/Example++ ->", "/Game/Example+ ->"),
        ("/Game/Arena ->", "/Game/Child+1 ->"),
    ] {
        let invalid = serde_json::from_str(&report.to_string().replace(old, new)).unwrap();
        assert_eq!(ids(&scan(&invalid, 1)), ["unreal/cook-selection-invalid"]);
    }
}
