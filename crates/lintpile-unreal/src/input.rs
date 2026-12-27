//! Compare one declared input contract with a versioned editor snapshot.
use std::collections::BTreeSet;

use lintpile_core::{Confidence, Diagnostic, FileContext, Hint, Location, RuleCategory, Severity};
use serde::Deserialize;

use super::object_path;

const INPUT_CONTRACT_VERSION: u32 = 1;

pub(super) const INVALID: &str = "unreal/input-snapshot-invalid";
pub(super) const MISSING: &str = "unreal/input-action-unmapped";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    engine: String,
    plan: Plan,
    contexts: Vec<Context>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    mode: String,
    target: String,
    revision: String,
    device: String,
    complete: bool,
    active: Vec<String>,
    required: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Context {
    path: String,
    mappings: Vec<Mapping>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    action: String,
    device: String,
    key: String,
    value_type: String,
    modifiers: Vec<String>,
    triggers: Vec<String>,
}

fn valid_row(row: &Mapping) -> bool {
    object_path(&row.action)
        && matches!(row.device.as_str(), "keyboard" | "gamepad" | "other")
        && !row.key.trim().is_empty()
        && !row.value_type.trim().is_empty()
        && row
            .modifiers
            .iter()
            .chain(&row.triggers)
            .all(|v| !v.trim().is_empty())
}

// rule-source: unreal/input-snapshot-invalid validate
fn validate(snapshot: &Snapshot) -> Result<(), &'static str> {
    let plan = &snapshot.plan;
    if snapshot.version != INPUT_CONTRACT_VERSION
        || [&snapshot.engine, &plan.target, &plan.mode, &plan.revision]
            .iter()
            .any(|v| v.trim().is_empty())
    {
        return Err("Expected version 1 with engine, target, mode and revision");
    }
    if !matches!(plan.device.as_str(), "keyboard" | "gamepad") {
        return Err("Expected a keyboard or gamepad contract");
    }
    if !super::covers_paths_once(
        &plan.active,
        snapshot.contexts.iter().map(|item| item.path.as_str()),
    ) {
        return Err("Supply each declared active context exactly once");
    }
    if !plan
        .required
        .iter()
        .chain(&plan.active)
        .all(|s| object_path(s))
        || !snapshot
            .contexts
            .iter()
            .flat_map(|c| &c.mappings)
            .all(valid_row)
    {
        return Err("Expected canonical object paths and valid mapping evidence");
    }
    Ok(())
}

// rule-source: unreal/input-action-unmapped lookup
fn analyze(ctx: &FileContext, text: &str) -> Result<Vec<Diagnostic>, String> {
    let snapshot: Snapshot = serde_json::from_str(text).map_err(|e| e.to_string())?;
    validate(&snapshot)?;
    let plan = snapshot.plan;
    if !plan.complete {
        return Ok(Vec::new());
    }
    let mapped: BTreeSet<_> = snapshot
        .contexts
        .iter()
        .flat_map(|c| &c.mappings)
        .filter(|row| row.device == plan.device)
        .map(|row| &row.action)
        .collect();
    let required: BTreeSet<_> = plan.required.iter().collect();
    let mut missing = Vec::new();
    for action in required.difference(&mapped) {
        let message = format!(
            "{} ({}): no default {} mapping for {action} in the declared active contexts",
            plan.mode, plan.target, plan.device
        );
        let diagnostic = Diagnostic::new(
            MISSING,
            super::LINTER_NAME,
            Severity::Warning,
            message,
            Location::file(ctx.rel_path.clone()),
        )
        .with_confidence(Confidence::High)
        .with_category(RuleCategory::Correctness);
        missing.push(diagnostic.with_hint(Hint::new(
            "Add a mapping or correct the mode's required actions and active contexts, then re-export.",
        )));
    }
    Ok(missing)
}

pub(super) fn check(ctx: &FileContext, text: &str) -> Vec<Diagnostic> {
    analyze(ctx, text).unwrap_or_else(|reason| {
        vec![Diagnostic::new(
            INVALID,
            super::LINTER_NAME,
            Severity::Error,
            reason,
            Location::file(ctx.rel_path.clone()),
        )
        .with_category(RuleCategory::Correctness)
        .with_confidence(Confidence::High)]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UnrealLinter;
    use lintpile_core::{Linter, LintpileConfig};
    use serde_json::{json, Value};

    fn snapshot() -> Value {
        json!({
            "version":1, "engine":"5.9",
            "plan":{"mode":"Arena","device":"gamepad","target":"Windows","revision":"123",
                    "complete":true,"active":["/Game/Base.Base"],"required":["/Game/Jump.Jump"]},
            "contexts":[{"path":"/Game/Base.Base","mappings":[{
                "action":"/Game/Jump.Jump","key":"SpaceBar","device":"keyboard",
                "value_type":"Boolean","modifiers":[],"triggers":[]
            }]}]
        })
    }

    fn check_file(name: &str, data: &Value) -> Vec<Diagnostic> {
        let ctx = FileContext::from_bytes(name.into(), name.into(), data.to_string().into_bytes());
        UnrealLinter.check_file(&ctx, &LintpileConfig::default())
    }

    const NAME: &str = "Arena.unreal-input.json";

    #[test]
    fn input_requires_a_mapping_in_an_active_context() {
        let mut data = snapshot();
        let found = check_file(NAME, &data);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rule_id, MISSING);
        assert!(found[0].message.contains("/Game/Jump.Jump"));
        assert_eq!(check_file("Arena.json", &data).len(), 0);
        data["plan"]["complete"] = json!(false);
        assert_eq!(check_file(NAME, &data).len(), 0);
        data["plan"]["complete"] = json!(true);
        data["plan"]["active"] = json!(["/Game/Base.Base", "/Feature/Overlay.Overlay"]);
        assert_eq!(check_file(NAME, &data)[0].rule_id, INVALID);
        data["contexts"].as_array_mut().unwrap().push(json!({"path":"/Feature/Overlay.Overlay","mappings":[{
            "action":"/Game/Jump.Jump","key":"Gamepad_FaceButton_Bottom","device":"gamepad",
            "value_type":"Boolean","modifiers":[],"triggers":["/Script/EnhancedInput.InputTriggerDown"]
        }]}));
        assert_eq!(check_file(NAME, &data).len(), 0);
        data["contexts"][1]["mappings"][0]["action"] = json!("/Other/Jump.Jump");
        assert_eq!(check_file(NAME, &data)[0].rule_id, MISSING);
    }

    #[test]
    fn reject_untrusted_snapshot_shapes_before_reporting_missing_actions() {
        for pointer in [
            "/version",
            "/engine",
            "/plan/revision",
            "/contexts/0/mappings/0/device",
            "/plan/device",
            "/contexts/0/path",
        ] {
            let mut data = snapshot();
            *data.pointer_mut(pointer).unwrap() = json!("");
            let found = check_file(NAME, &data);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].rule_id, INVALID);
        }
    }

    #[test]
    fn duplicate_contexts_do_not_establish_missing_actions() {
        let mut data = snapshot();
        let context = data["contexts"][0].clone();
        data["contexts"] = json!([context, context]);
        let found = check_file(NAME, &data);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rule_id, INVALID);
        assert_eq!(
            found[0].message,
            "Supply each declared active context exactly once"
        );

        data["plan"]["active"] = json!(["/Game/Base.Base", "/Game/Other.Other"]);
        data["contexts"][0]["path"] = json!("/Game/Other.Other");
        assert_eq!(check_file(NAME, &data)[0].rule_id, MISSING);
    }
}
