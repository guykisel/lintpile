//! Reconcile a predeclared obligation with observations from one validator.
use std::collections::{BTreeMap, BTreeSet};

use lintpile_core::{Confidence, Diagnostic, FileContext, Location, RuleCategory, Severity};
use serde::Deserialize;

const VALIDATION_VERSION: u32 = 1;

pub(super) const INVALID: &str = "unreal/validation-evidence-invalid";
pub(super) const OMITTED: &str = "unreal/validation-omission";

#[derive(Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Scope {
    engine: String,
    revision: String,
    platform: String,
    validator: String,
    roots: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    planned: Scope,
    required: Vec<String>,
    observed: Scope,
    registry_complete: bool,
    validation_complete: bool,
    objects: Vec<Observation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    path: String,
    stage: Stage,
}

/// Furthest verified step. A failed result still satisfies a coverage obligation.
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Enumerated,
    Declined,
    Eligible,
    Evaluated,
    Passed,
    Failed,
}

fn component(s: &str) -> bool {
    !s.is_empty()
        && !s.contains(['.', '\\', ':'])
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn in_scope(path: &str, roots: &BTreeSet<&str>) -> bool {
    let Some((package, object)) = path.split_once('.') else {
        return false;
    };
    super::object_path(path)
        && component(object)
        && package[1..].split('/').all(component)
        && package
            .match_indices('/')
            .any(|(end, _)| roots.contains(&package[..end]))
}

// rule-source: unreal/validation-evidence-invalid validate
fn reconcile(s: &Snapshot) -> Result<BTreeMap<&str, Stage>, &'static str> {
    let scope = &s.planned;
    if s.version != VALIDATION_VERSION
        || [
            &scope.engine,
            &scope.revision,
            &scope.platform,
            &scope.validator,
        ]
        .iter()
        .any(|v| v.trim().is_empty())
    {
        return Err("Expected version 1 with engine, revision, platform and validator");
    }
    let roots: BTreeSet<_> = scope.roots.iter().map(String::as_str).collect();
    if roots.is_empty()
        || roots.len() != scope.roots.len()
        || roots
            .iter()
            .any(|r| !r.starts_with('/') || !r[1..].split('/').all(component))
    {
        return Err("Declare unique absolute package roots without a trailing slash");
    }
    if s.planned != s.observed {
        return Err("Observed validation scope differs from the plan; check engine, revision, platform, validator and ordered roots");
    }
    if !s.registry_complete || !s.validation_complete {
        return Err("Incomplete registry or validator evidence; coverage is unknown");
    }
    let required: BTreeSet<_> = s.required.iter().collect();
    if required.len() != s.required.len() || required.iter().any(|p| !in_scope(p, &roots)) {
        return Err("Expected unique required object paths within the planned roots");
    }
    let mut seen = BTreeMap::new();
    for row in &s.objects {
        if !in_scope(&row.path, &roots) || seen.insert(row.path.as_str(), row.stage).is_some() {
            return Err("Expected one observation per enumerated object within the planned roots");
        }
    }
    Ok(seen)
}

// rule-source: unreal/validation-omission lookup
fn analyze(ctx: &FileContext, text: &str) -> Result<Vec<Diagnostic>, String> {
    let snapshot: Snapshot = serde_json::from_str(text).map_err(|err| err.to_string())?;
    let seen = reconcile(&snapshot)?;
    let mut gaps = Vec::new();
    for path in &snapshot.required {
        let reason = match seen.get(path.as_str()) {
            None => "not enumerated by the registry",
            Some(Stage::Enumerated) => "enumerated but not checked for eligibility",
            Some(Stage::Declined) => "declined by the validator",
            Some(Stage::Eligible) => "eligible but not evaluated",
            Some(Stage::Evaluated) => "evaluated without a recorded result",
            Some(Stage::Passed | Stage::Failed) => continue,
        };
        let validator = &snapshot.planned.validator;
        gaps.push(diagnostic(
            ctx,
            OMITTED,
            format!("{validator}: required object {path} was {reason}"),
        ));
    }
    Ok(gaps)
}

fn diagnostic(ctx: &FileContext, rule: &str, message: String) -> Diagnostic {
    Diagnostic::new(
        rule,
        super::LINTER_NAME,
        Severity::Error,
        message,
        Location::file(ctx.rel_path.clone()),
    )
    .with_category(RuleCategory::Correctness)
    .with_confidence(Confidence::High)
}

pub(super) fn check(ctx: &FileContext, text: &str) -> Vec<Diagnostic> {
    analyze(ctx, text).unwrap_or_else(|reason| vec![diagnostic(ctx, INVALID, reason)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UnrealLinter;
    use lintpile_core::{Linter, LintpileConfig};
    use serde_json::{json, Value};

    fn fixture() -> Value {
        let sample = include_str!("../../../docs/unreal-validation.md")
            .split_once("```json")
            .unwrap()
            .1
            .split_once("```")
            .unwrap()
            .0;
        serde_json::from_str(sample).unwrap()
    }

    fn run(snapshot: &Value) -> Vec<Diagnostic> {
        let path = "batch.unreal-validation.json";
        let ctx =
            FileContext::from_bytes(path.into(), path.into(), snapshot.to_string().into_bytes());
        UnrealLinter.check_file(&ctx, &LintpileConfig::default())
    }

    #[test]
    fn an_equal_count_cannot_replace_a_required_object() {
        let mut s = fixture();
        for (stage, reason) in [
            ("enumerated", "eligibility"),
            ("declined", "declined"),
            ("eligible", "not evaluated"),
            ("evaluated", "without a recorded result"),
        ] {
            s["objects"][2]["stage"] = json!(stage);
            let hits = run(&s);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].rule_id, OMITTED);
            assert!(hits[0].message.contains("/Game/Maps/A.Side"));
            assert!(hits[0].message.contains(reason));
        }
        s["objects"][2]["stage"] = json!("passed");
        assert_eq!(run(&s), Vec::new());
        s["objects"][2]["path"] = json!("/Game/Maps/A.Other");
        let hits = run(&s);
        assert_eq!(hits.len(), 1);
        assert!(hits[0]
            .message
            .contains("/Game/Maps/A.Side was not enumerated"));
        s["objects"] = json!([]);
        assert_eq!(run(&s).len(), 3);
        s["required"] = json!([]);
        assert_eq!(run(&s), Vec::new());
    }

    #[test]
    fn inconsistent_evidence_never_proves_an_omission() {
        for (path, value) in [
            ("/registry_complete", json!(false)),
            ("/validation_complete", json!(false)),
            ("/observed/platform", json!("Linux")),
            ("/observed/revision", json!("old")),
            ("/observed/validator", json!("Other")),
            ("/observed/engine", json!("5.8")),
            ("/observed/roots", json!(["/Game/Maps"])),
            ("/version", json!(2)),
            ("/required/0", json!("/Game/Maps/A.Side")),
            ("/objects/0/path", json!("/Game/Maps/A.Side")),
            ("/objects/0/path", json!("/ToolsExtra/B.B")),
            ("/required/0", json!("/Game/Maps/../B.B")),
            ("/objects/0/stage", json!("unknown")),
            ("/objects/0/path", json!("/Tools/B")),
        ] {
            let mut s = fixture();
            *s.pointer_mut(path).unwrap() = value;
            let hits = run(&s);
            assert_eq!(hits.len(), 1, "{path}");
            assert_eq!(hits[0].rule_id, INVALID, "{path}");
        }
    }
}
