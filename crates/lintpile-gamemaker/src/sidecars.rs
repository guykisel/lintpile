//! Compare observed scripts with a complete *local* list, never the reverse.
use super::{resources::portable, Object, LINTER_NAME, YY};
use camino::Utf8Path;
use lintpile_core::{
    Confidence, Diagnostic, Hint, LintpileConfig, Location, RuleCategory, Severity, SnapshotFiles,
    WorkspaceAnalysis, WorkspaceContext,
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const RULE: &str = "gamemaker/event-sidecar";
pub(super) fn active(config: &LintpileConfig) -> bool {
    config.effective_severity(RULE, Severity::Warning).is_some()
}

fn object_name(path: &Utf8Path) -> Option<&str> {
    let folder = path.parent()?;
    (folder.parent()?.file_name()? == "objects").then_some(folder.file_name()?)
}

pub(super) fn owner(path: &Utf8Path) -> bool {
    path.extension() == Some("yy")
        && object_name(path).is_some_and(|name| Some(name) == path.file_stem())
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Slot<'a> {
    Create,
    Step(i32),
    Draw(i32),
    Collision(&'a str),
}

fn script(path: &Utf8Path) -> Option<Slot<'_>> {
    let stem = path.file_name()?.strip_suffix(".gml")?;
    let (family, key) = stem.split_once('_')?;
    match family {
        "Create" if key == "0" => Some(Slot::Create),
        "Step" | "Draw" => {
            let num = key.parse::<i32>().ok()?;
            if num < 0 || num.to_string() != key {
                return None;
            }
            Some(if family == "Step" {
                Slot::Step(num)
            } else {
                Slot::Draw(num)
            })
        }
        "Collision"
            if key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') =>
        {
            Some(Slot::Collision(key))
        }
        _ => None,
    }
}

pub(super) fn candidate(path: &Utf8Path) -> bool {
    script(path).is_some() && object_name(path).is_some()
}

fn declarations(object: &Object) -> Option<BTreeSet<Slot<'_>>> {
    if object.resource_type != "GMObject" || object.resource_version != "2.0" {
        return None;
    }
    let mut slots = BTreeSet::new();
    for event in object.event_list.as_ref()? {
        if event.resource_type != "GMEvent" || event.resource_version != "2.0" {
            return None;
        }
        let slot = match (event.event_type, event.collision_object_id.as_ref()) {
            (0, None) if event.event_num == 0 => Slot::Create,
            (3, None) => Slot::Step(event.event_num),
            (8, None) => Slot::Draw(event.event_num),
            (4, Some(target)) if !target.name.is_empty() && !target.path.is_empty() => {
                Slot::Collision(&target.name)
            }
            // Some readers interpret a null target as self. Do not guess.
            (0 | 3 | 4 | 8, _) => return None,
            _ => continue,
        };
        slots.insert(slot);
    }
    Some(slots)
}

fn read_owner(
    files: &SnapshotFiles<'_>,
    descriptor: &Utf8Path,
    result: &mut WorkspaceAnalysis,
) -> Option<Object> {
    if !files.contains_key(descriptor) {
        return None;
    }
    let text = result.require(
        descriptor,
        "gamemaker.event-list.v1",
        files.text(descriptor).ok(),
    )?;
    let object = jsonc_parser::parse_to_serde_value::<Object>(&text, &YY).ok()?;
    (object.name == object_name(descriptor)?).then_some(object)
}

pub(super) fn check(
    ctx: &WorkspaceContext,
    config: &LintpileConfig,
    result: &mut WorkspaceAnalysis,
) {
    if !ctx.files.iter().any(|file| candidate(&file.rel_path)) {
        return;
    }
    let files = SnapshotFiles::new(ctx, config, |path| {
        (owner(path) || candidate(path)).then_some(path)
    });
    let mut groups = BTreeMap::new();
    for path in files.keys() {
        if let Some(slot) = script(path)
            && let Some(name) = object_name(path)
            && files.file(path).is_ok()
        {
            groups
                .entry(path.with_file_name(format!("{name}.yy")))
                .or_insert_with(Vec::new)
                .push((path, slot));
        }
    }
    for (descriptor, scripts) in groups {
        let Some(object) = read_owner(&files, &descriptor, result) else {
            continue;
        };
        let Some(slots) = declarations(&object) else {
            continue;
        };
        // rule-source: gamemaker/event-sidecar lookup
        for (path, slot) in scripts {
            if slots.contains(&slot) {
                continue;
            }
            let message = format!(
                "No matching local event in {:?} for {:?}",
                object.name,
                path.file_name().unwrap_or_default()
            );
            let hint = "Preserve the script and check its filename and event in GameMaker.";
            result.diagnostics.push(
                Diagnostic::new(
                    RULE,
                    LINTER_NAME,
                    Severity::Warning,
                    message,
                    Location::file(portable(path)),
                )
                .with_related(Location::file(portable(&descriptor)), "Object event list")
                .with_category(RuleCategory::Correctness)
                .with_confidence(Confidence::High)
                .with_hint(Hint::new(hint)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GameMakerLinter;
    use lintpile_core::{Inventory, Linter, RuleSeverityOverride};
    use lintpile_test_support::workspace;

    const OWNER: &str = "game/objects/Ship/Ship.yy";
    const FILE: &str = "game/objects/Ship/Collision_obj_rock.gml";
    const EMPTY: &str =
        r#"{"resourceType":"GMObject","resourceVersion":"2.0","name":"Ship","eventList":[],}"#;
    const ROCK: &str = r#"{"resourceType":"GMEvent","resourceVersion":"2.0","eventType":4,"eventNum":0,"collisionObjectId":{"name":"obj_rock","path":"objects/obj_rock/obj_rock.yy"}}"#;
    fn scan(object: &str, file: &str) -> Vec<Diagnostic> {
        let ctx = workspace([(OWNER, object.as_bytes().to_vec()), (file, vec![])]);
        GameMakerLinter.check_workspace(&ctx, &LintpileConfig::default())
    }
    #[test]
    fn collision_identity_uses_the_entire_local_target() {
        let wall = ROCK.replace("rock", "wall");
        let both = EMPTY.replace("[]", &format!("[{wall},{ROCK},]"));
        assert_eq!(scan(&both, FILE), Vec::new());
        let hits = scan(&EMPTY.replace("[]", &format!("[{wall}]")), FILE);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].rule_id, RULE);
        assert_eq!(hits[0].location.path, FILE);
        assert_eq!(hits[0].related[0].location.path, OWNER);
        assert_eq!(hits[0].confidence, Confidence::High);
        for other in [
            both.replace("GMEvent", "NewEvent"),
            both.replace("2.0", "2.1"),
            both.replace("collisionObjectId", "missing"),
            EMPTY.replace("eventList", "other"),
            EMPTY.replace("Ship", "Other"),
            EMPTY.replace("[]", "null"),
        ] {
            assert_eq!(scan(&other, &FILE.replace("rock", "moon")), Vec::new());
        }
    }
    #[test]
    fn only_canonical_files_beside_their_owner() {
        for name in ["Create_0.gml", "Step_1.gml", "Draw_64.gml"] {
            assert_eq!(
                scan(EMPTY, &FILE.replace("Collision_obj_rock.gml", name)).len(),
                1
            );
        }
        for name in [
            "Create_1.gml",
            "Step_01.gml",
            "Draw_-1.gml",
            "Collision_0.gml",
            "Collision_.gml",
            "Other_0.gml",
            "Step_1.gml.bak",
        ] {
            assert_eq!(
                scan(EMPTY, &FILE.replace("Collision_obj_rock.gml", name)),
                Vec::new()
            );
        }
        assert_eq!(scan(EMPTY, &FILE.replace("game/", "other/")), Vec::new());
        let child = EMPTY.replace(
            "\"eventList\"",
            r#""parentObjectId":{"name":"Base","path":"objects/Base/Base.yy"},"eventList""#,
        );
        assert_eq!(scan(&child, &FILE.replace("Ship", "Base")), Vec::new());
    }
    #[test]
    fn ambiguous_or_unreadable_evidence_is_not_a_mismatch() {
        let mut ctx = workspace([(OWNER, EMPTY.as_bytes().to_vec()), (FILE, vec![])]);
        let mut config = LintpileConfig::default();
        ctx.files.push(ctx.files[1].clone());
        assert_eq!(GameMakerLinter.check_workspace(&ctx, &config), Vec::new());
        ctx.files.pop();
        ctx.files[0].metadata.is_symlink = true;
        let result = GameMakerLinter.analyze_workspace(&ctx, &config);
        assert_eq!(result.diagnostics, Vec::new());
        assert_eq!(result.inventory, Inventory::Partial);
        config.rules.insert(RULE.into(), RuleSeverityOverride::Off);
        assert!(!GameMakerLinter.needs_workspace_manifest(Utf8Path::new(FILE), &config));
        assert_eq!(
            GameMakerLinter.analyze_workspace(&ctx, &config).inventory,
            Inventory::Complete
        );
    }
}
