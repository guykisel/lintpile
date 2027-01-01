use super::build_synthetic_ue5_uasset;
use crate::uasset::registry::{compare, Header, HeaderGap};
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn export() -> Value {
    serde_json::from_str(include_str!("../../../examples/registry.json")).unwrap()
}

#[test]
fn score_numbered_pairs_once_but_keep_overlapping_properties() {
    let mut bytes = build_synthetic_ue5_uasset(
        "/Game/Map",
        &["/Game/Ramp", "/Game/Extra", "/Script/Engine", "/Game/Map"],
        &[(-1, 1), (-1, 2), (-1, 3), (-1, 0)],
    );
    let number = bytes.len() - 40 + 24;
    bytes[number..number + 4].copy_from_slice(&1_i32.to_le_bytes());
    let headers = [("/Game/Map".into(), Header::from_prefix(&bytes))].into();
    let report = compare("5.9", "sample", headers, export().to_string().as_bytes()).unwrap();
    assert_eq!(report.score.candidates, 2);
    assert_eq!(report.score.confirmed, 1);
    assert_eq!(report.score.missed, 1);
    assert_eq!(report.score.confirmed_hard, 1);
    assert_eq!(report.score.confirmed_soft, 1);
    let pairs = &report.compared["/Game/Map"];
    assert_eq!(pairs.hard, ["/Game/Ramp_0".into()].into());
    assert_eq!(pairs.soft, pairs.hard);
    assert_eq!(pairs.unconfirmed, ["/Game/Extra".into()].into());
    assert_eq!(pairs.missed_hard, ["/Game/Ramp".into()].into());
    assert_eq!(pairs.missed_soft, pairs.missed_hard);
}

#[test]
fn withheld_sources_do_not_become_empty_edge_sets() {
    let bytes = build_synthetic_ue5_uasset("/Game/Map", &["/Game/Extra"], &[(-1, 0)]);
    let complete = || Header::from_prefix(&bytes);
    let headers = [
        (
            "/Game/Map".into(),
            Header::from_prefix(&bytes[..bytes.len() - 1]),
        ),
        ("/Game/Invalid".into(), Header::from_prefix(b"bad magic")),
        ("/Game/Unknown".into(), complete()),
        ("/Game/Unlisted".into(), complete()),
        ("/Game/Empty".into(), complete()),
    ]
    .into();
    let mut input = export();
    let mut empty = input["sources"][0]["queries"].clone();
    for targets in empty.as_object_mut().unwrap().values_mut() {
        *targets = json!([]);
    }
    for source in ["Invalid", "Missing", "Unknown", "Empty"] {
        let queries = if source == "Unknown" {
            Value::Null
        } else {
            empty.clone()
        };
        input["sources"]
            .as_array_mut()
            .unwrap()
            .push(json!({"package": format!("/Game/{source}"), "queries":queries}));
    }
    let report = compare("5.9", "sample", headers, input.to_string().as_bytes()).unwrap();
    assert_eq!(
        report.header_gaps,
        [
            ("/Game/Map".into(), HeaderGap::Incomplete),
            ("/Game/Invalid".into(), HeaderGap::Invalid),
            ("/Game/Missing".into(), HeaderGap::Missing),
        ]
        .into()
    );
    assert_eq!(
        report.registry_gaps,
        ["/Game/Unknown".into(), "/Game/Unlisted".into()].into()
    );
    assert_eq!(report.compared.len(), 1);
    assert_eq!(
        report.compared["/Game/Empty"].unconfirmed,
        ["/Game/Extra".into()].into()
    );
    assert_eq!(
        (
            report.score.candidates,
            report.score.confirmed,
            report.score.missed
        ),
        (1, 0, 0)
    );
}

#[test]
fn refuse_scope_drift_and_equal_count_substitutions_before_scoring() {
    let reject = |input: Value| {
        assert!(compare(
            "5.9",
            "sample",
            BTreeMap::new(),
            input.to_string().as_bytes()
        )
        .is_err());
    };
    for (key, value) in [
        ("version", json!(2)),
        ("revision", json!("other")),
        ("engine", json!("5.8")),
    ] {
        let mut input = export();
        input[key] = value;
        reject(input);
    }
    for query in ["all", "hard", "soft", "hard_game", "soft_editor"] {
        let mut input = export();
        input["sources"][0]["queries"][query][0] = json!("/Game/Other");
        reject(input);
    }
    let mut duplicate = export();
    let row = duplicate["sources"][0].clone();
    duplicate["sources"].as_array_mut().unwrap().push(row);
    reject(duplicate);
}

#[test]
fn no_imports_require_a_supported_complete_name_table() {
    let mut bytes = build_synthetic_ue5_uasset("/Game/Map", &["Unused"], &[]);
    let check = |input: &[u8]| {
        let headers = [("/Game/Map".into(), Header::from_prefix(input))].into();
        compare("5.9", "sample", headers, export().to_string().as_bytes()).unwrap()
    };
    let empty = check(&bytes);
    assert_eq!(empty.score.candidates, 0);
    assert_eq!(empty.score.missed, 2);
    bytes.pop();
    assert_eq!(
        check(&bytes).header_gaps["/Game/Map"],
        HeaderGap::Incomplete
    );
    bytes[12..16].copy_from_slice(&523_i32.to_le_bytes());
    assert_eq!(
        check(&bytes).header_gaps["/Game/Map"],
        HeaderGap::Unsupported
    );
}

#[test]
fn hard_and_soft_edges_keep_their_source_and_property() {
    let source = |name: &str, hard: &str, soft: &str| {
        json!({
            "package": name,
            "queries": {"all":[hard,soft], "hard":[hard], "soft":[soft],
                "hard_game":[hard], "hard_editor":[], "soft_editor":[soft], "soft_game":[]}
        })
    };
    let mut input = export();
    input["sources"] = json!([
        source("/Game/A", "/Game/X", "/Game/Y"),
        source("/Game/B", "/Game/Y", "/Game/X")
    ]);
    let headers = ["/Game/A", "/Game/B"].map(|name| {
        let bytes = build_synthetic_ue5_uasset(name, &["/Game/X"], &[(-1, 0)]);
        (name.into(), Header::from_prefix(&bytes))
    });
    let report = compare(
        "5.9",
        "sample",
        headers.into(),
        input.to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(report.score.confirmed, 2);
    assert_eq!(report.score.missed, 2);
    let a = &report.compared["/Game/A"];
    let b = &report.compared["/Game/B"];
    assert_eq!(a.hard, ["/Game/X".into()].into());
    assert_eq!(b.soft, a.hard);
    assert_eq!(a.missed_soft, ["/Game/Y".into()].into());
    assert_eq!(b.missed_hard, a.missed_soft);
    assert_eq!(a.soft, std::collections::BTreeSet::new());
    assert_eq!(b.hard, std::collections::BTreeSet::new());
}
