use super::*;
use crate::UnrealLinter;
use lintpile_core::{Linter, LintpileConfig};
use serde_json::{json, Value};

fn example() -> Value {
    let sample = include_str!("../../../../docs/unreal-cook-selection.md")
        .split_once("```json")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    serde_json::from_str(sample).unwrap()
}

fn run(report: &Value) -> Vec<Diagnostic> {
    let path = "job.unreal-cook-selection.json";
    let ctx = FileContext::from_bytes(path.into(), path.into(), report.to_string().into_bytes());
    UnrealLinter.check_file(&ctx, &LintpileConfig::default())
}

#[test]
fn budgets_distinguish_requests_from_selected_packages() {
    let mut s = example();
    s["allowed"]["selected"] = s["actual"]["selected"].clone();
    let findings = run(&s);
    assert_eq!(findings.len(), 1);
    assert_eq!(
        findings[0].message,
        "Unexpected cook root /Game/Arena from DirectoriesToAlwaysCook:Tools/Maps"
    );
    for source in [
        "Fallback:CookAllByDefault",
        "MapDefaults:Win64",
        "AssetManager:recursive",
        "Plugin:Tools",
    ] {
        s["actual"]["roots"][1]["source"] = json!(source);
        let findings = run(&s);
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.ends_with(source));
        let mut approved = s.clone();
        approved["allowed"] = s["actual"].clone();
        assert_eq!(run(&approved), Vec::new());
    }
    // A request can be filtered before final selection.
    s["actual"]["roots"] = s["allowed"]["roots"].clone();
    s["actual"]["selected"] = json!([]);
    s["instigators"] = json!([]);
    assert_eq!(run(&s), Vec::new());
}

#[test]
fn shortest_explanation_is_stable_through_overlaps_and_cycles() {
    let mut s = example();
    s["actual"]["roots"] = s["allowed"]["roots"].clone();
    s["actual"]["selected"] = json!(["/Game/Sky", "/Game/Arena", "/Tools/Grid"]);
    s["instigators"] = json!([
        {"from":"/Game/Arena","to":"/Game/Sky","reason":"Hard"},
        {"from":"/Game/Sky","to":"/Tools/Grid","reason":"Soft"},
        {"from":"/Tools/Grid","to":"/Game/Sky","reason":"Soft"}
    ]);
    let findings = run(&s);
    assert_eq!(findings.len(), 1);
    assert!(findings[0]
        .message
        .ends_with("PackageListFile:arena → /Game/Arena → Hard → /Game/Sky → Soft → /Tools/Grid"));
    let edges = s["instigators"].as_array_mut().unwrap();
    edges.push(json!({"from":"/Game/Arena","to":"/Tools/Grid","reason":"Direct"}));
    let direct = run(&s);
    assert_eq!(direct.len(), 1);
    assert!(direct[0]
        .message
        .ends_with("/Game/Arena → Direct → /Tools/Grid"));
    s["instigators"].as_array_mut().unwrap().reverse();
    assert_eq!(run(&s), direct);
}

#[test]
fn incomplete_or_contradictory_evidence_never_proves_expansion() {
    for (path, value) in [
        ("/version", json!(2)),
        ("/config", json!(" ")),
        ("/config_complete", json!(false)),
        ("/mounts_complete", json!(false)),
        ("/selection_complete", json!(false)),
        ("/observed/target", json!("Editor")),
        ("/observed/invocation", json!("other-list")),
        ("/mounts/1", json!("/Tool")),
        ("/mounts/1", json!("/Game")),
        ("/actual/roots/1/source", json!("PackageListFile:arena")),
        ("/actual/roots/0/package", json!("/Unknown/Other")),
        ("/allowed/selected/1", json!("/Game/Arena")),
        ("/allowed/selected/1", json!("/Game/X.X")),
        ("/allowed/selected/1", json!("/Game/Example++")),
        ("/instigators/0/from", json!("/Tools/Grid")),
        ("/instigators/0/to", json!("/Game/Absent")),
        ("/instigators/0/reason", json!("")),
        ("/instigators", json!([])),
    ] {
        let mut s = example();
        *s.pointer_mut(path).unwrap() = value;
        let findings = run(&s);
        assert_eq!(findings.len(), 1, "{path}");
        assert_eq!(findings[0].rule_id, INVALID, "{path}");
    }
}

#[test]
fn long_witnesses_keep_the_final_steps_without_expanding_every_prefix() {
    let mut s = example();
    let selected: Vec<_> = (0..20).map(|n| format!("/Game/Node{n}")).collect();
    s["instigators"] = Value::Array(
        selected
            .windows(2)
            .map(|pair| {
                json!({
                    "from":pair[0], "to":pair[1], "reason":"Link"
                })
            })
            .collect(),
    );
    s["actual"]["roots"] = json!([{"package":selected[0],"source":"Default"}]);
    s["allowed"]["roots"] = s["actual"]["roots"].clone();
    s["actual"]["selected"] = json!(selected);
    s["allowed"]["selected"] = json!(&selected[..19]);
    let hits = run(&s);
    assert_eq!(hits.len(), 1);
    assert!(hits[0].message.contains("… → /Game/Node7 → Link"));
    assert!(hits[0].message.ends_with("Link → /Game/Node19"));
}
