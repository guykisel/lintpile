//! Compare declared launch requirements with the editor's actual lookups.
use std::collections::BTreeSet;

use lintpile_core::{Confidence, Diagnostic, FileContext, Location, RuleCategory, Severity};
use serde::Deserialize;

const LAUNCH_VERSION: u32 = 1;

pub(super) const INVALID: &str = "unreal/launch-snapshot-invalid";
pub(super) const REFERENCE: &str = "unreal/launch-reference";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    engine: String,
    revision: String,
    platform: String,
    plan: Plan,
    default_map: Map,
    menus: Vec<Menu>,
    maps: Vec<String>,
    experiences: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    revision: String,
    platform: String,
    complete: bool,
    base: String,
    experience_type: String,
    menus: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Menu {
    path: String,
    map: Map,
    experience: Experience,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Map {
    requested: String,
    #[serde(deserialize_with = "Option::deserialize")]
    resolved: Option<String>,
    world: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Experience {
    requested: String,
    #[serde(deserialize_with = "Option::deserialize")]
    resolved: Option<String>,
    subclass: bool,
}

fn typed(id: &str, expected: &str) -> bool {
    id.split_once(':').is_some_and(|(kind, name)| {
        kind.eq_ignore_ascii_case(expected) && !name.trim().is_empty() && !name.contains(':')
    })
}

fn inventory(ids: &[String], kind: &str) -> Result<(), String> {
    if ids.iter().any(|id| !typed(id, kind))
        || ids.iter().collect::<BTreeSet<_>>().len() != ids.len()
    {
        return Err(format!("Expected unique {kind} primary IDs"));
    }
    Ok(())
}

// rule-source: unreal/launch-snapshot-invalid validate
fn validate(s: &Snapshot) -> Result<(), String> {
    let plan = &s.plan;
    if s.version != LAUNCH_VERSION
        || [&s.engine, &s.platform, &s.revision, &plan.experience_type]
            .iter()
            .any(|v| v.trim().is_empty())
        || plan.experience_type.contains(':')
        || !super::object_path(&plan.base)
    {
        return Err(
            "Expected launch v1 with engine, platform, revision, experience type and base class"
                .into(),
        );
    }
    if s.platform != plan.platform || s.revision != plan.revision {
        return Err("Editor platform or revision differs from the launch plan; re-export".into());
    }
    if !super::covers_paths_once(&plan.menus, s.menus.iter().map(|menu| menu.path.as_str()))
        || plan.menus.iter().any(|p| !super::object_path(p))
    {
        return Err("Supply each declared canonical menu path exactly once".into());
    }
    inventory(&s.maps, "Map")?;
    inventory(&s.experiences, &plan.experience_type)
}

fn diagnostic(ctx: &FileContext, id: &str, severity: Severity, message: String) -> Diagnostic {
    Diagnostic::new(
        id,
        super::LINTER_NAME,
        severity,
        message,
        Location::file(ctx.rel_path.clone()),
    )
    .with_category(RuleCategory::Correctness)
    .with_confidence(Confidence::High)
}

// rule-source: unreal/launch-reference lookup
fn inspect(
    requested: &str,
    resolved: Option<&str>,
    compatible: bool,
    expected: &str,
    primary: Option<(&str, &[String])>,
) -> Result<Option<String>, String> {
    if resolved.is_some_and(|p| !super::object_path(p)) || (compatible && resolved.is_none()) {
        return Err("Inconsistent resolved path and class evidence".into());
    }
    if let Some((kind, ids)) = primary {
        if !typed(requested, kind) {
            return Ok(Some(format!("expected a {kind} primary ID")));
        }
        // A successful lookup can be redirected; list membership alone cannot decide it.
        if resolved.is_none() && !ids.iter().any(|id| id.eq_ignore_ascii_case(requested)) {
            return Ok(Some(format!(
                "not listed or resolved by the editor Asset Manager as {kind}"
            )));
        }
    }
    Ok(match resolved {
        None => Some(format!("editor lookup did not resolve a {expected}")),
        Some(path) if !compatible => Some(format!("resolved to {path}, expected {expected}")),
        _ => None,
    })
}

fn analyze(ctx: &FileContext, text: &str) -> Result<Vec<Diagnostic>, String> {
    let s: Snapshot = serde_json::from_str(text).map_err(|e| e.to_string())?;
    validate(&s)?;
    let mut out = Vec::new();
    let mut report = |label: &str,
                      requested: &str,
                      resolved: Option<&str>,
                      compatible: bool,
                      expected: &str,
                      primary: Option<(&str, &[String])>|
     -> Result<(), String> {
        // Always validate the evidence, but never infer defects for partial plans.
        let reason = inspect(requested, resolved, compatible, expected, primary)?;
        if !s.plan.complete {
            return Ok(());
        }
        if let Some(reason) = reason {
            out.push(diagnostic(
                ctx,
                REFERENCE,
                Severity::Warning,
                format!(
                    "{} {label} ({requested}): {reason}; check the launch plan and re-export",
                    s.platform
                ),
            ));
        }
        Ok(())
    };
    let map = &s.default_map;
    report(
        "GameDefaultMap",
        &map.requested,
        map.resolved.as_deref(),
        map.world,
        "World",
        None,
    )?;
    for menu in &s.menus {
        let map = &menu.map;
        report(
            &format!("{} MapID", menu.path),
            &map.requested,
            map.resolved.as_deref(),
            map.world,
            "World",
            Some(("Map", &s.maps)),
        )?;
        let exp = &menu.experience;
        report(
            &format!("{} ExperienceID", menu.path),
            &exp.requested,
            exp.resolved.as_deref(),
            exp.subclass,
            &s.plan.base,
            Some((&s.plan.experience_type, &s.experiences)),
        )?;
    }
    Ok(out)
}

pub(super) fn check(ctx: &FileContext, text: &str) -> Vec<Diagnostic> {
    analyze(ctx, text)
        .unwrap_or_else(|reason| vec![diagnostic(ctx, INVALID, Severity::Error, reason)])
}

#[cfg(test)]
mod tests {
    use crate::{FileContext, Linter, LintpileConfig, UnrealLinter};
    use serde_json::{json, Value};

    fn snapshot() -> Value {
        json!({"version":1,"engine":"5.9","platform":"Windows","revision":"abc",
            "plan":{"platform":"Windows","revision":"abc","complete":true,"base":"/Script/Game.Mode","experience_type":"Mode","menus":["/Game/Menu.Menu"]},
            "default_map":{"requested":"/Game/Start.Start","resolved":"/Game/Start.Start","world":true},
            "maps":["Map:/Game/Arena"],"experiences":["Mode:Fight"],
            "menus":[{"path":"/Game/Menu.Menu",
                "map":{"requested":"Map:/Game/Arena","resolved":"/Game/Arena.Arena","world":true},
                "experience":{"requested":"Mode:Fight","resolved":"/Feature/Fight.Fight_C","subclass":true}}]})
    }
    fn run(data: &Value) -> Vec<String> {
        let name = "Game.unreal-launch.json";
        let ctx = FileContext::from_bytes(name.into(), name.into(), data.to_string().into_bytes());
        UnrealLinter
            .check_file(&ctx, &LintpileConfig::default())
            .into_iter()
            .map(|d| format!("{}: {}", d.rule_id, d.message))
            .collect()
    }
    #[test]
    fn unresolved_map_is_not_a_same_leaf_match() {
        let mut d = snapshot();
        assert_eq!(run(&d).len(), 0);
        d["menus"][0]["map"] = json!({"requested":"Map:/DLC/Arena","resolved":null,"world":false});
        let hits = run(&d);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].starts_with("unreal/launch-reference:"));
        assert!(hits[0].contains("Map:/DLC/Arena"));
        d["plan"]["complete"] = json!(false);
        assert_eq!(run(&d).len(), 0);
    }

    #[test]
    fn redirects_and_class_paths_are_not_inferred_from_names() {
        let mut d = snapshot();
        d["menus"][0]["experience"]["requested"] = json!("Mode:Legacy");
        d["menus"][0]["map"]["requested"] = json!("Map:/Old/Arena");
        assert_eq!(run(&d).len(), 0);
        d["menus"][0]["experience"]["subclass"] = json!(false);
        let hits = run(&d);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].contains("expected /Script/Game.Mode"));
        d["menus"][0]["experience"]["requested"] = json!("Other:Fight");
        assert!(run(&d)[0].contains("expected a Mode primary ID"));
        d["menus"][0]["experience"] =
            json!({"requested":"Mode:Fight","resolved":null,"subclass":false});
        assert!(run(&d)[0].contains("lookup did not resolve"));
    }
    #[test]
    fn wrong_default_map_is_independent_of_menu_registration() {
        let mut d = snapshot();
        d["default_map"]["world"] = json!(false);
        let hits = run(&d);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].contains("GameDefaultMap"));
        assert!(hits[0].contains("expected World"));
        d["default_map"]["resolved"] = Value::Null;
        assert!(run(&d)[0].contains("lookup did not resolve"));
    }
    #[test]
    fn stale_or_inconsistent_evidence_is_not_a_launch_defect() {
        for (key, value) in [
            ("revision", json!("different")),
            ("platform", json!("Linux")),
            ("version", json!(2)),
            ("menus", json!([])),
            ("maps", json!(["Other:Map"])),
        ] {
            let mut d = snapshot();
            d[key] = value;
            assert!(run(&d)[0].starts_with("unreal/launch-snapshot-invalid:"));
        }
        let mut d = snapshot();
        d["default_map"]["world"] = json!(false);
        d["menus"][0]["experience"]["resolved"] = Value::Null;
        let hits = run(&d);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].starts_with("unreal/launch-snapshot-invalid:"));
        d["menus"][0]["experience"]
            .as_object_mut()
            .unwrap()
            .remove("resolved");
        assert!(run(&d)[0].contains("missing field"));
    }

    #[test]
    fn partial_scope_still_requires_consistent_class_evidence() {
        let mut d = snapshot();
        d["default_map"]["world"] = json!(false);
        d["menus"][0]["experience"]["subclass"] = json!(false);
        assert_eq!(run(&d).len(), 2);
        d["plan"]["complete"] = json!(false);
        assert_eq!(run(&d).len(), 0);
        d["menus"][0]["experience"]["resolved"] = json!("Fight_C");
        assert!(run(&d)[0].starts_with("unreal/launch-snapshot-invalid:"));
    }

    #[test]
    fn duplicate_menu_declarations_are_not_launch_evidence() {
        let mut data = snapshot();
        data["plan"]["menus"] = json!(["/Game/Menu.Menu", "/Game/Menu.Menu"]);
        assert_eq!(run(&data), ["unreal/launch-snapshot-invalid: Supply each declared canonical menu path exactly once"]);

        data["plan"]["menus"][1] = json!("/Game/Other.Other");
        let mut other = data["menus"][0].clone();
        other["path"] = json!("/Game/Other.Other");
        data["menus"].as_array_mut().unwrap().insert(0, other);
        assert_eq!(run(&data), Vec::<String>::new());
    }
}
