use super::{fs, project, run, Value};
use serde_json::json;

#[test]
fn build_cs_boundaries_only_report_live_dependency_literals() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[[linters.arch.boundaries]]\nfrom='Game'\nforbid=['UnrealEd']\n",
    )
    .unwrap();
    let path = root.join("Game.Build.cs");
    let call = r#"PrivateDependencyModuleNames.Add("UnrealEd");"#;
    let check = |text: &str, code| {
        fs::write(&path, text).unwrap();
        let output = run(
            root,
            &["check", "--no-cache", "--format", "agent", "Game.Build.cs"],
            code,
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        serde_json::from_str::<Value>(&output).unwrap()["findings"].clone()
    };
    let quiet =
        format!("// {call}\n/* {call} */\nif (false) {{ {call} }}\n#if false\n{call}\n#endif\n");
    assert_eq!(check(&quiet, 0), serde_json::json!([]));
    let result = check(&format!("{quiet}{call}\n"), 1);
    assert_eq!(result.as_array().unwrap().len(), 1);
    assert_eq!(result[0]["rule_id"], "arch/forbidden-dependency");
    assert_eq!(result[0]["line"], 7);
    assert_eq!(result[0]["file"], "Game.Build.cs");
}

const BUILD_TRIALS: &str = include_str!("../../../../docs/build-cache-trials.md");

fn documented_trial(section: &str) -> Value {
    let example = section
        .split_once("```json")
        .expect("documented JSON block")
        .1
        .split_once("```")
        .expect("end of JSON block")
        .0;
    serde_json::from_str(example).expect("valid documented build trial")
}

#[test]
fn build_trial_needs_reuse_and_changed_bytes() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("lintpile.toml"), "").unwrap();
    let name = "cook.lintpile-build-trial.json";
    let check = |trial: &Value, expected: Option<&str>| {
        let bytes = format!("{trial}\n");
        fs::write(root.join(name), &bytes).unwrap();
        let output = run(
            root,
            &["check", "--require-source", "--format", "agent", name],
            i32::from(expected.is_some()),
        );
        let report: Value = serde_json::from_str(&output).unwrap();
        let hits = report["findings"].as_array().unwrap();
        assert_eq!(hits.len(), usize::from(expected.is_some()), "{hits:?}");
        if let Some(rule) = expected {
            assert_eq!(hits[0]["rule_id"], rule);
            assert_eq!(hits[0]["file"], name);
            assert_eq!(hits[0]["confidence"], "high");
            if rule == "arch/stale-build-reuse" {
                let message = hits[0]["message"].as_str().unwrap();
                let expected = if trial["factor"] == "tool" {
                    "Skipped action kept the old output after a tool change"
                } else {
                    "Cache hit kept the old output after a profile change"
                };
                assert!(message.starts_with(expected), "{message}");
            }
        }
        assert_eq!(fs::read_to_string(root.join(name)).unwrap(), bytes);
    };
    let stale = Some("arch/stale-build-reuse");
    let invalid = Some("arch/invalid-build-trial");
    let example = documented_trial(BUILD_TRIALS);
    let mut data = example.clone();
    check(&data, stale);
    check(&data, stale);
    data["decision"]["warm_key"] = json!("k2");
    check(&data, invalid);
    data["decision"] = json!({"kind":"skipped"});
    data["factor"] = json!("tool");
    check(&data, stale);
    data["decision"] = json!({"kind":"executed"});
    data["warm"]["producer"] = json!("run4");
    data["warm"]["output"] = json!("y");
    check(&data, None);
    data["warm"]["producer"] = json!("run2");
    check(&data, invalid);
    data["warm"]["producer"] = json!("run4");
    data["warm"]["output"] = json!("x");
    check(&data, invalid);
    let mut unchanged = example.clone();
    for row in ["clean", "repeat"] {
        unchanged[row]["output"] = json!("x");
    }
    check(&unchanged, None);
    for (field, bad) in [
        ("/complete", json!(false)),
        ("/version", json!(2)),
        ("/warm/context", json!("other")),
        ("/warm/input", json!("a")),
        ("/clean/input", json!("a")),
        ("/repeat/input", json!("a")),
        (
            "/decision",
            json!({"kind":"hit","seed_key":"","warm_key":""}),
        ),
        ("/decision", json!({"kind":"skipped","warm_key":"k1"})),
        ("/warm/output", json!("y")),
        ("/warm/producer", json!("other")),
        ("/repeat/producer", json!("run2")),
        ("/clean/output", json!("z")),
        ("/seed/input", json!("")),
    ] {
        let mut bad_trial = example.clone();
        *bad_trial.pointer_mut(field).unwrap() = bad;
        check(&bad_trial, invalid);
    }
    check(&json!({}), invalid);
    fs::write(root.join("ordinary.json"), format!("{example}\n")).unwrap();
    run(root, &["check", "ordinary.json"], 0);
}

#[test]
fn build_trial_distinguishes_a_stale_atlas_key_from_a_harmless_rename() {
    let dir = project();
    let root = dir.path();
    fs::write(root.join("lintpile.toml"), "").unwrap();
    let (_, section) = BUILD_TRIALS.split_once("## When a sprite rename").unwrap();
    let atlas = documented_trial(section);
    let mut payload_only = atlas.clone();
    let mut lost_rename = atlas.clone();
    for row in ["seed", "warm", "clean", "repeat"] {
        payload_only[row]["context"] = json!("payload-only");
        payload_only[row]["output"] = json!("11");
        lost_rename[row]["input"] = json!("same-content-digest");
    }
    let stale = "atlas.lintpile-build-trial.json";
    let quiet = "payload.lintpile-build-trial.json";
    let invalid = "missing-names.lintpile-build-trial.json";
    for (name, trial) in [
        (stale, atlas),
        (quiet, payload_only),
        (invalid, lost_rename),
    ] {
        fs::write(root.join(name), format!("{trial}\n")).unwrap();
    }
    let output = run(
        root,
        &[
            "check",
            "--require-source",
            "--format",
            "agent",
            stale,
            quiet,
            invalid,
        ],
        1,
    );
    let report: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(report["summary"]["files_scanned"], 3);
    let hits = report["findings"].as_array().unwrap();
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits.iter().any(|hit| hit["file"] == stale
        && hit["rule_id"] == "arch/stale-build-reuse"
        && hit["message"]
            .as_str()
            .unwrap()
            .starts_with("Skipped action kept the old output after a source change")));
    assert!(hits
        .iter()
        .any(|hit| hit["file"] == invalid && hit["rule_id"] == "arch/invalid-build-trial"));
}

#[test]
fn plugin_signature_preserves_enabled_edges_and_file_warning() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[[linters.arch.boundaries]]\nfrom='A'\nforbid=['B']\n",
    )
    .unwrap();
    let plugin =
        |name, enabled: bool| json!({"FileVersion":3,"Plugins":[{"Name":name,"Enabled":enabled}]});
    fs::write(root.join("B.uplugin"), format!("{}\n", plugin("A", true))).unwrap();
    let path = root.join("A.uplugin");
    for enabled in [true, false] {
        let descriptor = plugin("B", enabled);
        for signature in ["", "\u{feff}"] {
            let text = format!("{signature}{descriptor}\n");
            fs::write(&path, &text).unwrap();
            for scope in [None, Some("A.uplugin")] {
                let mut args = vec!["check", "--no-cache", "--format", "json"];
                args.extend(scope);
                let output = run(root, &args, i32::from(enabled));
                let report: Value = serde_json::from_str(&output).unwrap();
                let mut ids = Vec::new();
                for hit in report["diagnostics"].as_array().unwrap() {
                    assert_eq!(hit["location"]["path"], "A.uplugin");
                    ids.push(hit["rule_id"].as_str().unwrap());
                }
                ids.sort_unstable();
                let mut expected = Vec::new();
                if enabled {
                    expected.extend(["arch/forbidden-dependency", "arch/no-circular-dependencies"]);
                }
                if !signature.is_empty() {
                    expected.push("files/no-bom");
                }
                assert_eq!(ids, expected, "{scope:?} {text:?}");
                assert_eq!(fs::read_to_string(&path).unwrap(), text);
            }
        }
    }
}

#[test]
fn game_dependencies_resolve_only_within_their_domain() {
    let dir = project();
    let root = dir.path();
    let files = |name: &str, dep: &str| {
        [
            (
                format!("{name}.asmdef"),
                json!({"name":name,"references":[dep]}).to_string(),
            ),
            (
                format!("{name}.uplugin"),
                json!({"Plugins":[{"Name":dep}]}).to_string(),
            ),
            (
                format!("{name}.Build.cs"),
                format!(r#"PrivateDependencyModuleNames.Add("{dep}");"#),
            ),
        ]
    };
    for (i, (a, source)) in files("A", "B").iter().enumerate() {
        fs::write(root.join(a), source).unwrap();
        for (j, (b, target)) in files("B", "A").iter().enumerate() {
            fs::write(root.join(b), target).unwrap();
            let output = run(root, &["check", "--shadow", "--format", "json", b], 0);
            let report: Value = serde_json::from_str(&output).unwrap();
            let hits: Vec<_> = report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|d| d["rule_id"] == "arch/no-circular-dependencies")
                .collect();
            assert_eq!(hits.len(), usize::from(i == j), "{a} / {b}");
            if let Some(hit) = hits.first() {
                assert_eq!(hit["location"]["path"], a.as_str());
                assert_eq!(hit["related"][0]["location"]["path"], b.as_str());
            }
            fs::remove_file(root.join(b)).unwrap();
        }
        fs::remove_file(root.join(a)).unwrap();
    }
}

#[test]
fn unreal_external_dependency_needs_a_directory_witness() {
    let dir = project();
    let root = dir.path();
    fs::write(
        root.join("lintpile.toml"),
        "[linters.arch]\ncheck_circular_dependencies=false\n",
    )
    .unwrap();
    let source = r#"using System.IO;
using UnrealBuildTool;
class Game : ModuleRules {
    public Game(ReadOnlyTargetRules target) : base(target) {
        ExternalDependencies.Add(ModuleDirectory);
        var sdk = Path.Combine(ModuleDirectory, "SDK");
        ExternalDependencies.Add(Path.Combine(sdk, "v2.0"));
        ExternalDependencies.Add(Path.Combine(ModuleDirectory, "LICENSE"));
        ExternalDependencies.Add(Path.Combine(ModuleDirectory, "Generated"));
        if (false) ExternalDependencies.Add(ModuleDirectory);
        // ExternalDependencies.Add(ModuleDirectory);
    }
}
"#;
    fs::write(root.join("Game.Build.cs"), source).unwrap();
    fs::write(root.join("LICENSE"), "data\n").unwrap();
    fs::create_dir_all(root.join("SDK/v2.0")).unwrap();
    let check = || {
        let out = run(root, &["check", "--no-cache", "--format", "agent"], 0);
        let json: Value = serde_json::from_str(&out).unwrap();
        json["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["rule_id"] == "arch/unreal-external-dependency-directory")
            .map(|f| f["line"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(check(), [5]);
    fs::write(root.join("SDK/v2.0/Token.h"), "// provider\n").unwrap();
    assert_eq!(check(), [5, 7]);
    assert_eq!(
        fs::read_to_string(root.join("Game.Build.cs")).unwrap(),
        source
    );
}

#[test]
fn staged_external_dependencies_use_index_directory_evidence() {
    let dir = project();
    let root = dir.path();
    let git = super::init_git(root);
    fs::write(root.join("lintpile.toml"), "[workspace]\nvcs='git'\n").unwrap();
    git(&["add", "lintpile.toml"]);
    super::commit_fixture(&git, "initial");
    let source = r#"class Game : ModuleRules {
    public Game(ReadOnlyTargetRules target) : base(target) {
        ExternalDependencies.Add(Path.Combine(ModuleDirectory, "Index"));
        ExternalDependencies.Add(Path.Combine(ModuleDirectory, "Live"));
    }
}
"#;
    fs::write(root.join("Game.Build.cs"), source).unwrap();
    fs::create_dir(root.join("Index")).unwrap();
    fs::write(root.join("Index/item.txt"), "data\n").unwrap();
    git(&["add", "Game.Build.cs", "Index/item.txt"]);
    fs::rename(root.join("Index"), root.join("Live")).unwrap();
    for (args, line) in [
        (vec!["check", "--staged", "--format", "agent"], 3),
        (vec!["check", "--format", "agent"], 4),
    ] {
        let output = run(root, &args, 0);
        let report: Value = serde_json::from_str(&output).unwrap();
        let matches: Vec<_> = report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["rule_id"] == "arch/unreal-external-dependency-directory")
            .collect();
        assert_eq!(matches.len(), 1, "{output}");
        assert_eq!(matches[0]["line"], line);
    }
}

#[test]
fn cargo_default_run_checks_all_gates_and_preserves_their_sites() {
    let dir = project();
    let root = dir.path();
    let path = root.join("Cargo.toml");
    fs::write(
        root.join("lintpile.toml"),
        "[workspace]\ncache_dir = '.cache'\n[linters.files]\nline_ending = 'crlf'\n",
    )
    .unwrap();
    let text = r#"# café
[package]
name = "tools"
"default\u002drun" = "cook"
[[bin]]
name = "cook"
required-features = ["core", "editor", "gpu"]
[features]
default = ["core"]
core = []
editor = ["gpu"]
gpu = []
"#
    .replace('\n', "\r\n");
    fs::write(&path, &text).unwrap();
    let check = |fresh| {
        let mut args = vec!["check", "--shadow", "--format", "json", "Cargo.toml"];
        if fresh {
            args.insert(1, "--no-cache");
        }
        let report = super::run_json(root, &args, 0);
        assert_eq!(report["metrics"]["files_scanned"], 1);
        report
    };
    let cold = check(false);
    let hits = &cold["diagnostics"];
    assert_eq!(hits.as_array().unwrap().len(), 1, "{cold}");
    let hit = &hits[0];
    assert_eq!(hit["rule_id"], "arch/cargo-default-run-features");
    assert_eq!(hit["severity"], "hint");
    assert!(hit["fix"].is_null());
    let span = |token: &str| {
        let start = text.find(token).unwrap();
        json!({"start":start,"end":start+token.len()})
    };
    assert_eq!(hit["location"]["span"], span("\"editor\""));
    assert_eq!(hit["related"][0]["location"]["span"], span("\"cook\""));
    assert_eq!(hit["related"][1]["location"]["span"], span("\"gpu\""));
    let warm = check(false);
    assert_eq!(warm["metrics"]["cache_hits"], 1);
    assert_eq!(warm["diagnostics"], *hits);
    assert_eq!(check(true)["diagnostics"], *hits);
    fs::write(&path, text.replace("[\"core\"]", "[\"core\", \"editor\"]")).unwrap();
    assert_eq!(check(false)["diagnostics"], json!([]));
}
