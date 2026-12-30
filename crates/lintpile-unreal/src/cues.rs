//! Explicit notify requirements for one initialized Gameplay Cue manager.
use std::collections::{BTreeMap, BTreeSet};

use lintpile_core::{Confidence, Diagnostic, FileContext, Location, RuleCategory, Severity};
use serde::Deserialize;

pub(super) const INVALID: &str = "unreal/cue-snapshot-invalid";
pub(super) const PROVIDER: &str = "unreal/cue-provider";
const CUE_VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    engine: String,
    manager: String,
    revision: String,
    plan: Plan,
    roots: Vec<String>,
    #[serde(deserialize_with = "observations")]
    features: BTreeMap<String, String>,
    // Missing means unobserved. Only an explicit null means unmapped.
    #[serde(deserialize_with = "observations")]
    routes: BTreeMap<String, Option<String>>,
}

// Reject repeated decoded names before the last observation can hide a mismatch.
fn observations<'de, D: serde::Deserializer<'de>, V: Deserialize<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, V>, D::Error> {
    struct Observations<V>(std::marker::PhantomData<V>);

    impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for Observations<V> {
        type Value = BTreeMap<String, V>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object with unique feature names or cue tags")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut observations = BTreeMap::new();
            while let Some((name, value)) = map.next_entry()? {
                if observations.insert(name, value).is_some() {
                    return Err(serde::de::Error::custom(
                        "duplicate feature name or cue tag",
                    ));
                }
            }
            Ok(observations)
        }
    }

    deserializer.deserialize_map(Observations(std::marker::PhantomData))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    mode: String,
    revision: String,
    complete: bool,
    required: Vec<Requirement>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirement {
    tag: String,
    notify: String,
    #[serde(deserialize_with = "Option::deserialize")]
    feature: Option<String>,
}

fn cue(tag: &str) -> bool {
    tag.starts_with("GameplayCue.") && tag.split('.').all(|s| !s.trim().is_empty())
}

// rule-source: unreal/cue-snapshot-invalid validate
fn validate(s: &Snapshot) -> Result<(), String> {
    if s.version != CUE_VERSION
        || !super::object_path(&s.manager)
        || s.engine.trim().is_empty()
        || s.plan.mode.trim().is_empty()
        || s.revision.trim().is_empty()
        || s.revision != s.plan.revision
    {
        return Err("Expected v1 manager, engine, mode and matching revision".into());
    }
    if s.roots.is_empty()
        || s.roots
            .iter()
            .any(|p| !p.starts_with('/') || p.trim_matches('/').is_empty())
        || s.features
            .iter()
            .any(|(name, state)| name.trim().is_empty() || state.trim().is_empty())
    {
        return Err("Expected mounted runtime scan roots and named feature states".into());
    }
    if s.routes.is_empty()
        || s.routes
            .iter()
            .any(|(tag, path)| !cue(tag) || path.as_deref().is_some_and(|p| !super::object_path(p)))
    {
        return Err(
            "Expected observed Gameplay Cue routes with object paths or explicit null".into(),
        );
    }
    let mut seen = BTreeSet::new();
    for req in &s.plan.required {
        if !cue(&req.tag)
            || !seen.insert(req.tag.to_ascii_lowercase())
            || !super::object_path(&req.notify)
            || req.feature.as_ref().is_some_and(|v| v.trim().is_empty())
        {
            return Err(
                "Expected unique required tags with notify paths and a feature name or null".into(),
            );
        }
    }
    Ok(())
}

fn under_root(path: &str, root: &str) -> bool {
    let root = root.trim_end_matches('/');
    path.get(..root.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(root))
        && path.as_bytes().get(root.len()) == Some(&b'/')
}

// rule-source: unreal/cue-provider lookup
fn mismatch(s: &Snapshot, req: &Requirement) -> Option<String> {
    let actual = s.routes.get(&req.tag)?.as_deref();
    if actual.is_some_and(|p| p.eq_ignore_ascii_case(&req.notify)) {
        return None;
    }
    let activation = match &req.feature {
        None => "project".to_owned(),
        Some(name) => {
            let state = s.features.get(name)?;
            // Registration can install paths before feature activation.
            if !matches!(state.as_str(), "Registered" | "Loaded" | "Active") {
                return None;
            }
            format!("{name} {state}")
        }
    };
    // Roots explain mismatches, never override an observed manager route.
    let inside = s.roots.iter().any(|root| under_root(&req.notify, root));
    let scope = if inside { "inside" } else { "outside" };
    Some(format!(
        "{} ({activation}): {} expected {} ({scope} runtime scan roots); {} reports {}. \
         Check registration and notify tags, then recapture.",
        s.plan.mode,
        req.tag,
        req.notify,
        s.manager,
        actual.unwrap_or("unmapped")
    ))
}

fn diagnostic(ctx: &FileContext, rule: &str, severity: Severity, message: String) -> Diagnostic {
    Diagnostic::new(
        rule,
        super::LINTER_NAME,
        severity,
        message,
        Location::file(ctx.rel_path.clone()),
    )
    .with_category(RuleCategory::Correctness)
    .with_confidence(Confidence::High)
}

fn analyze(ctx: &FileContext, text: &str) -> Result<Vec<Diagnostic>, String> {
    let snapshot: Snapshot = serde_json::from_str(text).map_err(|e| e.to_string())?;
    validate(&snapshot)?;
    if !snapshot.plan.complete {
        return Ok(Vec::new());
    }
    Ok(snapshot
        .plan
        .required
        .iter()
        .filter_map(|req| mismatch(&snapshot, req))
        .map(|msg| diagnostic(ctx, PROVIDER, Severity::Warning, msg))
        .collect())
}

pub(super) fn check(ctx: &FileContext, text: &str) -> Vec<Diagnostic> {
    analyze(ctx, text)
        .unwrap_or_else(|reason| vec![diagnostic(ctx, INVALID, Severity::Error, reason)])
}

#[cfg(test)]
mod tests {
    use crate::{FileContext, Linter, LintpileConfig, UnrealLinter};
    use serde_json::{json, Value};

    fn sample() -> Value {
        json!({"version":1,"engine":"5.9","manager":"/Script/Game.Manager","revision":"a",
        "plan":{"revision":"a","complete":true,"mode":"Arena","required":[{"tag":"GameplayCue.Fire","notify":"/Pack/Extra/Fire.Fire_C","feature":"Pack"}]},
        "features":{"Pack":"Registered"},"roots":["/Pack/GameplayCues","/Pack/Extras"],"routes":{"GameplayCue.Fire":null}})
    }
    fn run(d: &impl std::fmt::Display) -> Vec<String> {
        let name = "Arena.unreal-cues.json";
        let ctx = FileContext::from_bytes(name.into(), name.into(), d.to_string().into_bytes());
        UnrealLinter
            .check_file(&ctx, &LintpileConfig::default())
            .into_iter()
            .map(|h| format!("{}: {}", h.rule_id, h.message))
            .collect()
    }

    #[test]
    fn reject_repeated_routes_and_features_in_either_order() {
        // Keep the repeated members in the input bytes, not a JSON value.
        let snapshot = sample().to_string();
        let route = r#""GameplayCue.Fire":null"#;
        let feature = r#""Pack":"Registered""#;
        for (original, other) in [
            (route, r#""GameplayCue.Fire":"/Pack/Extra/Fire.Fire_C""#),
            (route, r#""\u0047ameplayCue.Fire":null"#),
            (feature, r#""Pack":"Installed""#),
            (feature, r#""\u0050ack":"Registered""#),
        ] {
            for pair in [format!("{original},{other}"), format!("{other},{original}")] {
                let hits = run(&snapshot.replace(original, &pair));
                assert_eq!(hits.len(), 1, "{pair}");
                assert!(
                    hits[0].starts_with("unreal/cue-snapshot-invalid:"),
                    "{pair}"
                );
            }
        }
        let distinct = snapshot
            .replace(
                route,
                r#""GameplayCue.Ice":null,"\u0047ameplayCue.Fire":null"#,
            )
            .replace(feature, r#""Other":"Installed","\u0050ack":"Registered""#);
        assert_eq!(run(&distinct), run(&snapshot));
    }

    #[test]
    fn only_registered_required_providers_with_known_routes() {
        let mut d = sample();
        let hits = run(&d);
        assert_eq!(hits.len(), 1);
        assert!(hits[0].starts_with("unreal/cue-provider:"));
        assert!(hits[0].contains("outside"));
        assert!(hits[0].contains("Registered"));
        d["features"]["Pack"] = json!("Installed");
        assert_eq!(run(&d).len(), 0);
        d["features"] = json!({});
        assert_eq!(run(&d).len(), 0);
    }

    #[test]
    fn root_requires_a_segment_boundary() {
        assert!(super::under_root("/Pack/Extra/F.F_C", "/pack/EXTRA/"));
        assert!(!super::under_root("/Pack/Extras/F.F_C", "/Pack/Extra"));
        assert!(!super::under_root("/Else/Extra/F.F_C", "/Pack/Extra"));
        assert!(!super::under_root("/Pack/É/F.F_C", "/Pack/E"));
    }

    #[test]
    fn effective_route_wins_over_directory_guesses() {
        let mut d = sample();
        d["routes"]["GameplayCue.Fire"] = json!("/Pack/Extra/Fire.Fire_C");
        assert_eq!(run(&d).len(), 0);
        d["roots"] = json!(["/Pack/Extra/"]);
        d["routes"]["GameplayCue.Fire"] = json!("/Other/Fire.Fire_C");
        for state in ["Loaded", "Active"] {
            d["features"]["Pack"] = json!(state);
            let hits = run(&d);
            assert_eq!(hits.len(), 1);
            assert!(hits[0].contains("inside"));
            assert!(hits[0].contains("/Other/Fire.Fire_C"));
        }
        d["features"]["Pack"] = json!("Unregistering");
        assert_eq!(run(&d).len(), 0);
    }

    #[test]
    fn no_inference_from_unobserved_or_optional_tags() {
        let mut d = sample();
        d["plan"]["required"][0]["feature"] = Value::Null;
        d["features"] = json!({});
        assert_eq!(run(&d).len(), 1);
        d["plan"]["complete"] = json!(false);
        assert_eq!(run(&d).len(), 0);
        d["plan"]["complete"] = json!(true);
        d["routes"] = json!({"GameplayCue.Native":null});
        assert_eq!(run(&d).len(), 0);
    }

    #[test]
    fn reject_stale_or_incomplete_evidence() {
        for (key, value) in [
            ("version", json!(3)),
            ("revision", json!("b")),
            ("roots", json!([])),
            ("routes", json!({"GameplayCue.Fire":"Fire_C"})),
        ] {
            let mut d = sample();
            d[key] = value;
            assert!(run(&d)[0].starts_with("unreal/cue-snapshot-invalid:"));
        }
        let mut d = sample();
        d["plan"]["required"][0]
            .as_object_mut()
            .unwrap()
            .remove("feature");
        assert!(run(&d)[0].contains("missing field"));
    }
}
