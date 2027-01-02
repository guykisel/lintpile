use crate::uasset::registry::calibration::{compare, Report, Target, Transition};
use serde_json::{json, Value};

const MAP: &str = "/P/Maps/A";
const ACTOR: &str = "/P/__ExternalActors__/Maps/A/1/X";
const OBJECT: &str = "/P/__ExternalObjects__/Maps/A/2/Y";
const SIBLING: &str = "/P/__ExternalActors__/Maps/AB/1/X";
const OTHER: &str = "/Game/__ExternalObjects__/Maps/A/2/Y";
const QUIET: &str = "/P/Maps/B";

fn empty() -> Value {
    json!({"all":[],"hard":[],"soft":[],"hard_game":[],"hard_editor":[],"soft_game":[],"soft_editor":[]})
}

fn capture() -> Value {
    let row = json!({"engine":"5.9","revision":"sample",
        "on_disk":{(MAP):"world",(QUIET):"world",(ACTOR):"other",(OBJECT):"other",(SIBLING):"other",(OTHER):"other"},
        "queries":{(MAP):empty(),(QUIET):empty()}});
    json!({"version":1,"discovery":row,"rescan":row,"repeat":row})
}

fn check(input: &Value) -> Result<Report, String> {
    compare("5.9", "sample", input.to_string().as_bytes())
}

#[test]
fn equal_totals_and_identical_union_still_expose_a_property_swap() {
    let mut input = capture();
    let mut row = json!({"all":[ACTOR,OBJECT],"hard":[ACTOR],"soft":[ACTOR,OBJECT],
        "hard_game":[ACTOR],"hard_editor":[],"soft_game":[ACTOR],"soft_editor":[OBJECT]});
    input["discovery"]["queries"][MAP] = row.clone();
    row["soft_game"] = json!([OBJECT]);
    row["soft_editor"] = json!([ACTOR]);
    input["rescan"]["queries"][MAP] = row.clone();
    input["repeat"]["queries"][MAP] = row;
    let report = check(&input).unwrap();
    assert!(!report.stable());
    assert_eq!(
        report.worlds[MAP].discovery_to_rescan,
        Transition::Changed {
            targets: [
                (ACTOR.into(), Target::ExternalActorPath),
                (OBJECT.into(), Target::ExternalObjectPath)
            ]
            .into()
        }
    );
    assert_eq!(report.worlds[MAP].rescan_to_repeat, Transition::Stable);
    assert_eq!(report.worlds[QUIET].discovery_to_rescan, Transition::Stable);
    let output = serde_json::to_value(report).unwrap();
    for phase in ["discovery", "rescan", "repeat"] {
        let saved = &output["worlds"][MAP][phase];
        assert_eq!(
            saved["soft_game"],
            input[phase]["queries"][MAP]["soft_game"]
        );
        assert_eq!(saved["hard_game"], json!([ACTOR]));
    }
}

#[test]
fn repeat_only_changes_and_unrelated_targets_are_not_silently_dropped() {
    let mut input = capture();
    assert!(check(&input).unwrap().stable());
    for key in ["all", "hard", "hard_editor"] {
        input["repeat"]["queries"][MAP][key] = json!([OTHER, SIBLING]);
    }
    let report = check(&input).unwrap();
    assert!(!report.stable());
    assert_eq!(report.worlds[MAP].discovery_to_rescan, Transition::Stable);
    assert_eq!(
        report.worlds[MAP].rescan_to_repeat,
        Transition::Changed {
            targets: [
                (OTHER.into(), Target::Other),
                (SIBLING.into(), Target::Other)
            ]
            .into()
        }
    );
}

#[test]
fn unknown_is_not_empty_even_if_both_queries_are_unavailable() {
    let mut input = capture();
    input["rescan"]["queries"][MAP] = Value::Null;
    input["repeat"]["queries"][MAP] = Value::Null;
    let report = check(&input).unwrap();
    assert!(!report.stable());
    assert_eq!(
        report.worlds[MAP].discovery_to_rescan,
        Transition::Unavailable
    );
    assert_eq!(report.worlds[MAP].rescan_to_repeat, Transition::Unavailable);
}

#[test]
fn reject_changed_scope_even_when_no_edges_change() {
    for (key, value) in [("engine", "5.8"), ("revision", "other")] {
        let mut input = capture();
        input["rescan"][key] = json!(value);
        assert!(check(&input).is_err());
    }
    let mut input = capture();
    input["repeat"]["on_disk"]
        .as_object_mut()
        .unwrap()
        .remove(OTHER);
    assert!(check(&input).is_err());
    for name in [MAP, "/P/Unknown", "/P/../Drop"] {
        let mut input = capture();
        for key in ["all", "soft", "soft_game"] {
            input["rescan"]["queries"][MAP][key] = json!([name]);
        }
        assert!(check(&input).is_err());
    }
    let mut input = capture();
    input["discovery"]["queries"][MAP]["soft_game"] = json!([ACTOR]);
    assert!(check(&input).is_err());
    let mut input = capture();
    for phase in ["discovery", "rescan", "repeat"] {
        input[phase]["on_disk"][MAP] = json!("other");
    }
    assert!(check(&input).is_err());
    let duplicate =
        capture()
            .to_string()
            .replacen("\"queries\":{", r#""queries":{"/P/Maps/A":null,"#, 1);
    assert!(compare("5.9", "sample", duplicate.as_bytes()).is_err());
}

#[test]
fn discovery_can_omit_an_edge_that_stabilizes_after_a_rescan() {
    let bytes = include_bytes!("../../../examples/world_calibration.json");
    let report = compare("5.9", "sample", bytes).unwrap();
    let world = &report.worlds["/P/Map"];
    assert_eq!(
        world.discovery_to_rescan,
        Transition::Changed {
            targets: [(
                "/P/__ExternalActors__/Map/1/X".into(),
                Target::ExternalActorPath
            )]
            .into()
        }
    );
    assert_eq!(world.rescan_to_repeat, Transition::Stable);
    assert!(compare("5.9", "stale", bytes).is_err());
}
