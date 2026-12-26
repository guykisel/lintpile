//! A narrow Blueprint execution projection, not a runtime cost model.
use std::collections::BTreeSet;

use lintpile_core::{Confidence, Diagnostic, FileContext, Hint, Location, RuleCategory, Severity};
use serde::Deserialize;

const TICK_PATH_VERSION: u32 = 1;
pub(super) const INVALID_COMPONENT: &str = "unreal/component-snapshot-invalid";
pub(super) const INVALID_ACTOR: &str = "unreal/actor-snapshot-invalid";
pub(super) const QUERY: &str = "unreal/tick-actor-query";
pub(super) const INVALID: &str = "unreal/widget-snapshot-invalid";
pub(super) const WRITE: &str = "unreal/widget-tick-default-write";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Owner {
    Widget,
    Actor,
    Component,
}

impl Owner {
    pub(super) fn from_path(path: &str) -> Option<Self> {
        if path.ends_with(".unreal-component.json") {
            Some(Self::Component)
        } else if path.ends_with(".unreal-actor.json") {
            Some(Self::Actor)
        } else if path.ends_with(".unreal-widget.json") {
            Some(Self::Widget)
        } else {
            None
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    engine: String,
    revision: String,
    widgets: Option<Vec<String>>,
    actors: Option<Vec<String>>,
    components: Option<Vec<String>>,
    graphs: Vec<TickPath>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TickPath {
    path: String,
    tick: String,
    start_with_tick_enabled: Option<bool>,
    then: Option<String>,
    calls: Vec<Call>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    node: String,
    reference: String,
    then: Option<String>,
    defaults: Vec<String>,
}

impl TickPath {
    fn connected(&self) -> bool {
        let mut seen = BTreeSet::from([&self.tick]);
        let mut next = self.then.as_ref();
        for call in &self.calls {
            if next != Some(&call.node) || call.node.is_empty() || !seen.insert(&call.node) {
                return false;
            }
            next = call.then.as_ref();
        }
        next.is_none()
    }
}

// rule-source: unreal/actor-snapshot-invalid validate
// rule-source: unreal/component-snapshot-invalid validate
// rule-source: unreal/widget-snapshot-invalid validate
fn valid(snapshot: &Snapshot, kind: Owner) -> bool {
    let ((Owner::Actor, Some(paths), None, None)
    | (Owner::Widget, None, Some(paths), None)
    | (Owner::Component, None, None, Some(paths))) = (
        kind,
        &snapshot.actors,
        &snapshot.widgets,
        &snapshot.components,
    )
    else {
        return false;
    };
    let owners: BTreeSet<_> = paths.iter().map(String::as_str).collect();
    let mut events = BTreeSet::new();
    snapshot.version == TICK_PATH_VERSION
        && !snapshot.engine.trim().is_empty()
        && !snapshot.revision.trim().is_empty()
        && !owners.is_empty()
        && owners.len() == paths.len()
        && owners
            .iter()
            .all(|s| s.starts_with('/') && s.contains('.') && !s.contains(':'))
        && snapshot.graphs.iter().all(|graph| {
            graph
                .path
                .split_once(':')
                .is_some_and(|(owner, graph)| owners.contains(owner) && !graph.is_empty())
                && !graph.tick.is_empty()
                && events.insert((&graph.path, &graph.tick))
                && graph.connected()
        })
}

// Class iteration and world-wide filtering have different scaling behavior.
fn query_cost(reference: &str) -> Option<&'static str> {
    match reference {
        "GameplayStatics.GetAllActorsOfClass" | "GameplayStatics.GetAllActorsOfClassWithTag" => {
            Some("query cost can grow with the actor class population")
        }
        "GameplayStatics.GetAllActorsWithTag" | "GameplayStatics.GetAllActorsWithInterface" => {
            Some("query can search actors across the world")
        }
        _ => None,
    }
}

// rule-source: unreal/tick-actor-query trace
fn inspect(ctx: &FileContext, graph: &TickPath, kind: Owner, out: &mut Vec<Diagnostic>) {
    use std::fmt::Write;
    let event = match kind {
        Owner::Actor => "ReceiveTick",
        Owner::Widget => "Tick",
        Owner::Component => "ActorComponent.ReceiveTick",
    };
    let mut witness = format!("{}: {event} ({})", graph.path, graph.tick);
    for call in &graph.calls {
        let _ = write!(
            witness,
            " --then/execute--> {} ({})",
            call.reference, call.node
        );
        if let Some(reason) = query_cost(&call.reference) {
            let diagnostic = Diagnostic::new(
                QUERY,
                super::LINTER_NAME,
                Severity::Hint,
                format!("{witness}: {reason}"),
                Location::file(ctx.rel_path.clone()),
            )
            .with_category(RuleCategory::Performance)
            .with_confidence(Confidence::Low);
            out.push(diagnostic.with_hint(Hint::new(
                "Measure Tick frequency and query time in Unreal Insights before changing how actor membership is tracked.",
            )));
            break;
        }
        // Never assume an arbitrary call returns synchronously. The editor
        // adapter already stops at non-call nodes, including macros and guards.
        // rule-source: unreal/widget-tick-default-write trace
        let value = match call.reference.as_str() {
            "TextBlock.SetText" => Some("InText"),
            "SizeBox.SetWidthOverride" => Some("InWidthOverride"),
            "SizeBox.SetHeightOverride" => Some("InHeightOverride"),
            "MaterialInstanceDynamic.SetScalarParameterValue" => Some("Value"),
            "Image.GetDynamicMaterial" | "Border.GetDynamicMaterial" => None,
            _ => break,
        };
        let Some(pin) = value else { continue };
        if kind != Owner::Widget {
            continue;
        }
        if !call.defaults.iter().any(|name| name == pin) {
            continue;
        }
        if pin == "Value" && !call.defaults.iter().any(|name| name == "ParameterName") {
            continue;
        }
        let diagnostic = Diagnostic::new(
            WRITE,
            super::LINTER_NAME,
            Severity::Hint,
            format!("{witness} writes the default on `{pin}`"),
            Location::file(ctx.rel_path.clone()),
        )
        .with_category(RuleCategory::Performance)
        .with_confidence(Confidence::Low);
        out.push(diagnostic.with_hint(Hint::new(
            "Profile call frequency and invalidations in Slate Insights. Check whether the target changes before moving work off Tick.",
        )));
        // One witness per event, even for long sequences of setters.
        break;
    }
}

fn analyze(ctx: &FileContext, text: &str, kind: Owner) -> Result<Vec<Diagnostic>, String> {
    let snapshot: Snapshot = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if !valid(&snapshot, kind) {
        return Err(
            "Expected a version 1 snapshot matching the filename with scoped, contiguous Tick paths".into(),
        );
    }
    let mut out = Vec::new();
    for graph in &snapshot.graphs {
        // A component may be enabled later. Never borrow its owner's default,
        // or let a component-only flag silence an Actor or widget finding.
        match (kind, graph.start_with_tick_enabled) {
            (Owner::Component, Some(false)) => (),
            (Owner::Component, Some(true)) | (Owner::Widget | Owner::Actor, None) => {
                inspect(ctx, graph, kind, &mut out);
            }
            _ => return Err("Only component Tick records require start_with_tick_enabled".into()),
        }
    }
    Ok(out)
}

pub(super) fn check(ctx: &FileContext, text: &str, kind: Owner) -> Vec<Diagnostic> {
    analyze(ctx, text, kind).unwrap_or_else(|reason| {
        vec![Diagnostic::new(
            match kind {
                Owner::Actor => INVALID_ACTOR,
                Owner::Widget => INVALID,
                Owner::Component => INVALID_COMPONENT,
            },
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
            "version":1, "engine":"5.9", "revision":"abc", "widgets":["/Game/Menu.Menu"],
            "graphs":[{"path":"/Game/Menu.Menu:EventGraph", "tick":"Event", "then":"Setter",
            "calls":[{"node":"Setter", "reference":"TextBlock.SetText", "then":null,
                      "defaults":["InText"]}]}]
        })
    }

    fn run(data: &Value) -> Vec<Diagnostic> {
        run_named("Test.unreal-widget.json", data)
    }

    fn run_named(name: &str, data: &Value) -> Vec<Diagnostic> {
        let ctx = FileContext::from_bytes(name.into(), name.into(), data.to_string().into_bytes());
        UnrealLinter.check_file(&ctx, &LintpileConfig::default())
    }

    #[test]
    fn actor_queries_require_recognized_gameplay_statics_calls() {
        let mut data = snapshot();
        for name in [
            "GetAllActorsOfClass",
            "GetAllActorsOfClassWithTag",
            "GetAllActorsWithTag",
            "GetAllActorsWithInterface",
        ] {
            data["graphs"][0]["calls"][0]["reference"] = json!(format!("GameplayStatics.{name}"));
            let found = run(&data);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].rule_id, "unreal/tick-actor-query");
            assert_eq!(found[0].severity, Severity::Hint);
            assert!(found[0].message.contains(name));
            data["graphs"][0]["calls"][0]["reference"] = json!(format!("self.{name}"));
            assert_eq!(run(&data).len(), 0);
        }
    }

    #[test]
    fn actor_tick_requires_matching_scope_and_stops_at_unknown_calls() {
        let name = "World.unreal-actor.json";
        let mut data = snapshot();
        assert_eq!(run_named(name, &data)[0].rule_id, INVALID_ACTOR);
        data["actors"] = data.as_object_mut().unwrap().remove("widgets").unwrap();
        assert_eq!(run(&data)[0].rule_id, INVALID);
        // Widget-only default writes must not bleed into the Actor rule.
        assert_eq!(run_named(name, &data).len(), 0);
        data["graphs"][0]["calls"][0]["reference"] = json!("GameplayStatics.GetAllActorsWithTag");
        let hits = run_named(name, &data);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rule_id, QUERY);
        assert!(hits[0]
            .message
            .contains("ReceiveTick (Event) --then/execute--> GameplayStatics.GetAllActorsWithTag"));
        data["graphs"][0]["then"] = json!("Delay");
        data["graphs"][0]["calls"].as_array_mut().unwrap().insert(0,
            json!({"node":"Delay", "reference":"KismetSystemLibrary.Delay", "then":"Setter", "defaults":[]}));
        assert_eq!(run_named(name, &data).len(), 0);
    }

    #[test]
    fn component_tick_requires_its_own_enabled_default() {
        let name = "Sensor.unreal-component.json";
        let invalid = "unreal/component-snapshot-invalid";
        let mut data = snapshot();
        data["graphs"][0]["calls"][0]["reference"] = json!("GameplayStatics.GetAllActorsWithTag");
        data["components"] = data.as_object_mut().unwrap().remove("widgets").unwrap();
        data["graphs"][0]["start_with_tick_enabled"] = json!(true);
        let found = run_named(name, &data);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rule_id, QUERY);
        assert!(found[0].message.contains("ActorComponent.ReceiveTick"));
        assert_eq!(
            run_named("Wrong.unreal-actor.json", &data)[0].rule_id,
            INVALID_ACTOR
        );
        assert_eq!(run(&data)[0].rule_id, INVALID);
        data["graphs"][0]["start_with_tick_enabled"] = json!(false);
        assert_eq!(run_named(name, &data).len(), 0);
        data["graphs"][0]
            .as_object_mut()
            .unwrap()
            .remove("start_with_tick_enabled");
        assert_eq!(run_named(name, &data)[0].rule_id, invalid);
        assert_eq!(run_named(name, &snapshot())[0].rule_id, invalid);
    }

    #[test]
    fn component_flags_cannot_suppress_other_tick_kinds() {
        let mut data = snapshot();
        data["graphs"][0]["start_with_tick_enabled"] = json!(false);
        assert_eq!(run(&data)[0].rule_id, INVALID);
        data["actors"] = data.as_object_mut().unwrap().remove("widgets").unwrap();
        assert_eq!(
            run_named("World.unreal-actor.json", &data)[0].rule_id,
            INVALID_ACTOR
        );
    }

    #[test]
    fn widget_tick_defaults_are_advisory() {
        let mut data = snapshot();
        let found = run(&data);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].rule_id, WRITE);
        assert_eq!(found[0].severity, Severity::Hint);
        assert!(found[0]
            .message
            .contains("Tick (Event) --then/execute--> TextBlock.SetText (Setter)"));
        data["graphs"][0]["calls"][0]["defaults"] = json!([]);
        assert_eq!(run(&data).len(), 0);
        data["graphs"][0]["then"] = Value::Null;
        data["graphs"][0]["calls"] = json!([]);
        assert_eq!(run(&data).len(), 0);
    }

    #[test]
    fn stop_at_unknown_calls_and_dynamic_parameters() {
        let mut data = snapshot();
        data["graphs"][0]["then"] = json!("Getter");
        data["graphs"][0]["calls"] = json!([
            {"node":"Getter","reference":"Image.GetDynamicMaterial","then":"Setter","defaults":[]},
            {"node":"Setter","reference":"MaterialInstanceDynamic.SetScalarParameterValue",
            "then":null,"defaults":["Value"]}
        ]);
        assert_eq!(run(&data).len(), 0);
        data["graphs"][0]["calls"][1]["defaults"] = json!(["Value", "ParameterName"]);
        assert_eq!(run(&data)[0].rule_id, WRITE);
        data["graphs"][0]["calls"][0]["reference"] = json!("KismetSystemLibrary.Delay");
        assert_eq!(run(&data).len(), 0);
    }

    #[test]
    fn reject_wrong_scope_and_broken_or_cyclic_witnesses() {
        for (pointer, value) in [
            ("/version", json!(2)),
            ("/graphs/0/path", json!("/Game/Other.Other:EventGraph")),
            ("/graphs/0/then", json!("Other")),
            ("/graphs/0/calls/0/then", json!("Setter")),
        ] {
            let mut data = snapshot();
            *data.pointer_mut(pointer).unwrap() = value;
            let found = run(&data);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].rule_id, INVALID);
        }
    }
}
