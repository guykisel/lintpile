//! Check explicit collision contracts against the editor, not raw INI fragments.
use lintpile_core::{Confidence, Diagnostic, FileContext, Location, RuleCategory, Severity};
use serde::Deserialize;
use std::collections::BTreeSet;

const VERSION: u32 = 1;

pub(super) const CONTRACT: &str = "unreal/collision-contract";
pub(super) const INVALID: &str = "unreal/collision-snapshot-invalid";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u32,
    engine: String,
    revision: String,
    platform: String,
    plan: Plan,
    aliases: Vec<Alias>,
    channels: Vec<Channel>,
    redirects: Vec<Redirect>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    revision: String,
    platform: String,
    complete: bool,
    header: String,
    contracts: Vec<Contract>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Contract {
    alias: String,
    channel: String,
    profiles: Vec<Profile>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Alias {
    name: String,
    slot: u8,
    line: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Channel {
    slot: u8,
    name: String,
    profiles: Vec<Profile>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Redirect {
    old: String,
    new: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    name: String,
    response: String,
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.trim() == s
        && s.is_ascii()
        && !s.chars().any(char::is_control)
        && !s.eq_ignore_ascii_case("None")
}
fn valid_profiles(profiles: &[Profile]) -> bool {
    let mut seen = BTreeSet::new();
    profiles.iter().all(|p| {
        valid_name(&p.name)
            && seen.insert(p.name.to_ascii_lowercase())
            && matches!(p.response.as_str(), "Block" | "Ignore" | "Overlap")
    })
}
impl Snapshot {
    // rule-source: unreal/collision-snapshot-invalid validate
    fn validate(&self) -> Result<(), String> {
        let p = &self.plan;
        if self.version != VERSION
            || self.engine.trim().is_empty()
            || self.platform.trim().is_empty()
            || self.platform != p.platform
            || self.revision.trim().is_empty()
            || self.revision != p.revision
            || p.header.trim().is_empty()
            || p.contracts.is_empty()
        {
            return Err("Expected version 1, engine, matching revision and platform, header and explicit contracts".into());
        }
        self.validate_channels()?;
        let mut seen = BTreeSet::new();
        for a in &self.aliases {
            if !(1..=50).contains(&a.slot)
                || a.line == 0
                || !valid_name(&a.name)
                || !seen.insert(&a.name)
            {
                return Err("Invalid or ambiguous direct alias".into());
            }
        }
        seen.clear();
        for c in &p.contracts {
            if !valid_name(&c.alias)
                || !seen.insert(&c.alias)
                || !valid_name(&c.channel)
                || !valid_profiles(&c.profiles)
            {
                return Err("Invalid or ambiguous collision contract".into());
            }
        }
        Ok(())
    }

    fn validate_channels(&self) -> Result<(), String> {
        let mut slots = BTreeSet::new();
        let mut names = BTreeSet::new();
        for c in &self.channels {
            if !(1..=50).contains(&c.slot)
                || !slots.insert(c.slot)
                || !valid_name(&c.name)
                || !names.insert(c.name.to_ascii_lowercase())
                || !valid_profiles(&c.profiles)
            {
                return Err("Invalid or ambiguous custom collision channel or response".into());
            }
        }
        names.clear();
        for r in &self.redirects {
            if !valid_name(&r.old)
                || !valid_name(&r.new)
                || !names.insert(r.old.to_ascii_lowercase())
            {
                return Err("Invalid or ambiguous channel redirect".into());
            }
        }
        Ok(())
    }

    // UCollisionProfile::ReturnContainerIndexFromChannelName: active name
    // first, otherwise one redirect lookup, never a transitive walk.
    fn resolve(&self, name: &str) -> Option<&Channel> {
        // Never let a stale redirect of a built-in name select a custom slot.
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "worldstatic"
                | "worlddynamic"
                | "pawn"
                | "visibility"
                | "camera"
                | "physicsbody"
                | "vehicle"
                | "destructible"
        ) {
            return None;
        }
        let find = |n: &str| {
            self.channels
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(n))
        };
        find(name).or_else(|| {
            let redirect = self
                .redirects
                .iter()
                .find(|r| r.old.eq_ignore_ascii_case(name))?;
            find(&redirect.new)
        })
    }
    // rule-source: unreal/collision-contract lookup
    fn compare(&self) -> Vec<String> {
        let mut out = Vec::new();
        for c in &self.plan.contracts {
            let Some(alias) = self.aliases.iter().find(|a| a.name == c.alias) else {
                continue;
            };
            let Some(actual) = self.channels.iter().find(|ch| ch.slot == alias.slot) else {
                continue;
            };
            let Some(expected) = self.resolve(&c.channel) else {
                continue;
            };
            let source = format!(
                "{}:{} defines {} as ECC_GameTraceChannel{} ({})",
                self.plan.header, alias.line, alias.name, alias.slot, actual.name
            );
            if alias.slot != expected.slot {
                let route = if c.channel.eq_ignore_ascii_case(&expected.name) {
                    expected.name.clone()
                } else {
                    format!("{} -> {}", c.channel, expected.name)
                };
                out.push(format!(
                    "{source}; {} CollisionProfile.DefaultChannelResponses maps {route} to ECC_GameTraceChannel{}",
                    self.platform, expected.slot
                ));
                continue;
            }
            for want in &c.profiles {
                if let Some(found) = actual
                    .profiles
                    .iter()
                    .find(|p| p.name.eq_ignore_ascii_case(&want.name))
                    && found.response != want.response
                {
                    out.push(format!(
                        "{source}; {} CollisionProfile.Profiles[{}] responds {}, expected {}",
                        self.platform, found.name, found.response, want.response
                    ));
                }
            }
        }
        out
    }
}
fn analyze(text: &str) -> Result<Vec<String>, String> {
    let s: Snapshot = serde_json::from_str(text).map_err(|e| e.to_string())?;
    s.validate()?;
    Ok(if s.plan.complete {
        s.compare()
    } else {
        Vec::new()
    })
}
pub(super) fn check(ctx: &FileContext, text: &str) -> Vec<Diagnostic> {
    let report = |id, level, msg| {
        Diagnostic::new(
            id,
            super::LINTER_NAME,
            level,
            msg,
            Location::file(ctx.rel_path.clone()),
        )
        .with_category(RuleCategory::Correctness)
        .with_confidence(Confidence::High)
    };
    match analyze(text) {
        Err(e) => vec![report(INVALID, Severity::Error, e)],
        Ok(messages) => messages
            .into_iter()
            .map(|m| report(CONTRACT, Severity::Warning, m))
            .collect(),
    }
}
#[cfg(test)]
mod tests {
    use crate::{FileContext, Linter, LintpileConfig, UnrealLinter};
    use serde_json::{json, Value};
    fn sample() -> Value {
        json!({"version":1,"engine":"5.9","platform":"Windows","revision":"a",
        "plan":{"revision":"a","platform":"Windows","complete":true,"header":"Source/Trace.h",
        "contracts":[{"alias":"TRACE_USE","channel":"Interaction","profiles":[{"name":"Pawn","response":"Block"}]}]},
        "aliases":[{"name":"TRACE_USE","slot":1,"line":7}],
        "channels":[{"slot":1,"name":"Interaction","profiles":[{"name":"Pawn","response":"Block"}]},
        {"slot":2,"name":"Weapon","profiles":[]}],"redirects":[]})
    }
    fn run(d: &Value) -> Vec<String> {
        let name = "Game.unreal-collision.json";
        let ctx = FileContext::from_bytes(name.into(), name.into(), d.to_string().into_bytes());
        UnrealLinter
            .check_file(&ctx, &LintpileConfig::default())
            .into_iter()
            .map(|d| format!("{}: {}", d.rule_id, d.message))
            .collect()
    }
    #[test]
    fn swap_effective_slots() {
        let mut d = sample();
        assert_eq!(run(&d), Vec::<String>::new());
        d["channels"][0]["slot"] = json!(2);
        d["channels"][1]["slot"] = json!(1);
        let out = run(&d);
        assert_eq!(out.len(), 1);
        for part in [
            "unreal/collision-contract",
            "Source/Trace.h:7",
            "TRACE_USE",
            "Interaction",
            "Weapon",
            "ECC_GameTraceChannel1",
            "ECC_GameTraceChannel2",
        ] {
            assert!(out[0].contains(part));
        }
        d["plan"]["complete"] = json!(false);
        assert_eq!(run(&d), Vec::<String>::new());
    }
    #[test]
    fn profile_response_requires_resolved_alias_and_positive_evidence() {
        let mut d = sample();
        d["plan"]["contracts"][0]["channel"] = json!("Old");
        d["channels"][0]["profiles"][0]["response"] = json!("Ignore");
        assert_eq!(run(&d), Vec::<String>::new());
        d["redirects"] =
            json!([{"old":"OLD","new":"interaction"},{"old":"Interaction","new":"Weapon"}]);
        let out = run(&d);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("Pawn] responds Ignore, expected Block"));
        d["plan"]["contracts"][0]["channel"] = json!("Interaction");
        assert_eq!(run(&d), out);
        d["channels"][0]["profiles"] = json!([]);
        assert_eq!(run(&d), Vec::<String>::new());
        d["aliases"] = json!([]);
        d["plan"]["contracts"][0]["channel"] = json!("Weapon");
        assert_eq!(run(&d), Vec::<String>::new());
    }
    #[test]
    fn redirected_swap_reports_both_names_but_not_a_second_hop() {
        let mut d = sample();
        d["plan"]["contracts"][0]["channel"] = json!("Legacy");
        d["redirects"] = json!([{"old":"Legacy","new":"Weapon"},{"old":"Older","new":"Legacy"}]);
        let out = run(&d);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("Legacy -> Weapon to ECC_GameTraceChannel2"));
        d["plan"]["contracts"][0]["channel"] = json!("Older");
        assert_eq!(run(&d), Vec::<String>::new());
    }
    #[test]
    fn custom_range_and_engine_name_precedence() {
        let mut d = sample();
        d["aliases"][0]["slot"] = json!(50);
        d["channels"][1]["slot"] = json!(50);
        assert!(run(&d)[0].contains("ECC_GameTraceChannel50"));
        d["plan"]["contracts"][0]["channel"] = json!("Visibility");
        d["redirects"] = json!([{"old":"Visibility","new":"Interaction"}]);
        assert_eq!(run(&d), Vec::<String>::new());
    }
    #[test]
    fn reject_stale_ambiguous_or_invalid_facts() {
        for (path, value) in [
            ("/platform", json!("Linux")),
            ("/revision", json!("b")),
            ("/channels/0/slot", json!(2)),
            ("/aliases/0/slot", json!(51)),
            ("/channels/0/name", json!("WEAPON")),
            ("/plan/contracts/0/profiles/0/response", json!("Maybe")),
            (
                "/redirects",
                json!([{"old":"a","new":"b"},{"old":"A","new":"c"}]),
            ),
        ] {
            let mut d = sample();
            *d.pointer_mut(path).unwrap() = value;
            let out = run(&d);
            assert_eq!(out.len(), 1);
            assert!(out[0].starts_with(super::INVALID));
        }
    }
}
