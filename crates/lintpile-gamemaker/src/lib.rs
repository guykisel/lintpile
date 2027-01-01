//! Manifest-local `GameMaker` checks. Never infer disk presence from a scoped scan.
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, Linter, LintpileConfig, Location, RuleCategory,
    RuleMaturity, RuleMetadata, Severity,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const LINTER_NAME: &str = "gamemaker";
const COLLISION: &str = "gamemaker/resource-collision";
const ROOM: &str = "gamemaker/room-order";

const DUPLICATE: &str = "gamemaker/duplicate-event";
const TARGET: &str = "gamemaker/collision-target";
const PARENT: &str = "gamemaker/self-parent";

pub struct GameMakerLinter;

impl Linter for GameMakerLinter {
    fn name(&self) -> &'static str {
        LINTER_NAME
    }
    fn expects_source(&self, path: &camino::Utf8Path, _: &LintpileConfig) -> bool {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("yyp") || ext.eq_ignore_ascii_case("yy"))
    }
    fn check_file(&self, ctx: &FileContext, config: &LintpileConfig) -> Vec<Diagnostic> {
        let mut diags = Vec::new();
        if !ctx.is_binary && self.expects_source(&ctx.rel_path, config) {
            check(ctx, &mut diags);
        }
        diags
    }
    fn rules(&self) -> Vec<RuleMetadata> {
        let rules = [
            (
                COLLISION,
                "GameMaker resource path collision",
                "Reports repeated resource paths, including ASCII case collisions.",
            ),
            (
                ROOM,
                "GameMaker room order mismatch",
                "Checks room order names and paths against declared resources.",
            ),
            (
                DUPLICATE,
                "Duplicate object event",
                "Reports repeated event slots on one object, distinguishing collision targets.",
            ),
            (
                TARGET,
                "Missing collision target",
                "Reports a collision event with no named object path.",
            ),
            (
                PARENT,
                "Self-referencing object parent",
                "Reports an object that declares itself as its parent.",
            ),
        ];
        rules
            .into_iter()
            .map(|(id, name, description)| RuleMetadata {
                id: id.into(),
                name: name.into(),
                description: description.into(),
                linter: LINTER_NAME.into(),
                category: RuleCategory::Correctness,
                confidence: Confidence::High,
                default_severity: Severity::Warning,
                tags: vec![LINTER_NAME.into()],
                requires: BTreeMap::new(),
                fixable: false,
                maturity: RuleMaturity::Preview,
                docs_url: Some(
                    "https://github.com/guykisel/lintpile/blob/main/docs/game-dsls.md#gamemaker"
                        .into(),
                ),
            })
            .collect()
    }
}

#[derive(Deserialize)]
struct Project {
    #[serde(rename = "resourceType")]
    kind: String,
    #[serde(rename = "resourceVersion")]
    version: String,
    resources: Vec<Resource>,
    #[serde(default, rename = "RoomOrderNodes")]
    order: Vec<Room>,
}

#[derive(Deserialize)]
struct Resource {
    id: Asset,
}

#[derive(Deserialize)]
struct Room {
    #[serde(rename = "roomId")]
    id: Asset,
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Asset {
    name: String,
    path: String,
}

// YY permits trailing commas. Only erase one after a possible value, never
// inside a string or after an opening delimiter (e.g. the invalid `[,]`).
fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Option<T> {
    let mut bytes = text.trim_start_matches('\u{feff}').as_bytes().to_vec();
    let mut quoted = false;
    let mut escaped = false;
    let mut comma = None;
    let mut after_value = false;
    for i in 0..bytes.len() {
        let byte = bytes[i];
        if quoted {
            if !escaped && byte == b'"' {
                quoted = false;
            }
            escaped = !escaped && byte == b'\\';
        } else if !byte.is_ascii_whitespace() {
            if matches!(byte, b']' | b'}')
                && let Some(index) = comma
            {
                bytes[index] = b' ';
            }
            quoted = byte == b'"';
            comma = (after_value && byte == b',').then_some(i);
            after_value = !matches!(byte, b'[' | b'{' | b',' | b':');
        }
    }
    serde_json::from_slice(&bytes).ok()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Object {
    resource_type: String,
    resource_version: String,
    name: String,
    parent_object_id: Option<Asset>,
    #[serde(default)]
    event_list: Vec<Handler>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Handler {
    resource_type: String,
    resource_version: String,
    event_type: u32,
    event_num: i32,
    collision_object_id: Option<Asset>,
}

fn check(ctx: &FileContext, diags: &mut Vec<Diagnostic>) {
    let mut report = |id, message, hint| {
        diags.push(
            Diagnostic::new(
                id,
                LINTER_NAME,
                Severity::Warning,
                message,
                Location::file(ctx.rel_path.clone()),
            )
            .with_category(RuleCategory::Correctness)
            .with_confidence(Confidence::High)
            .with_hint(Hint::new(hint)),
        );
    };
    if ctx
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yy"))
    {
        let Some(object) = ctx.text().and_then(parse::<Object>) else {
            return;
        };
        if object.resource_type != "GMObject" || object.resource_version != "2.0" {
            return;
        }
        // rule-source: gamemaker/self-parent scan
        if let Some(parent) = object.parent_object_id
            && parent.name == object.name
            && !object.name.is_empty()
            && ctx.rel_path.ends_with(&parent.path)
            && parent.path.starts_with("objects/")
        {
            report(
                PARENT,
                format!("Object {:?} is its own parent", object.name),
                "Remove the parent or select a different object.",
            );
        }
        check_events(&object.event_list, report);
        return;
    }
    let Some(project) = ctx.text().and_then(parse::<Project>) else {
        return;
    };
    if project.kind != "GMProject" || project.version != "2.0" {
        return;
    }
    let mut paths = BTreeMap::new();
    let mut assets = BTreeSet::new();
    // rule-source: gamemaker/resource-collision scan
    for (index, resource) in project.resources.iter().enumerate() {
        let path = &resource.id.path;
        let first = paths.entry(path.to_ascii_lowercase()).or_insert(index);
        if *first != index {
            report(
                COLLISION,
                format!("resources[{index}] path {path:?} collides with resources[{first}] on case-insensitive filesystems"),
                "Resolve duplicate registrations or rename the conflicting resource in GameMaker.",
            );
        }
        assets.insert(&resource.id);
    }
    // rule-source: gamemaker/room-order scan
    for (index, room) in project.order.iter().enumerate() {
        if !assets.contains(&room.id) {
            report(
                ROOM,
                format!(
                    "RoomOrderNodes[{index}] has no matching resource for {:?} at {:?}",
                    room.id.name, room.id.path
                ),
                "Restore the room registration or update its room order entry, including case.",
            );
        }
    }
}

fn check_events(events: &[Handler], mut report: impl FnMut(&'static str, String, &'static str)) {
    let mut slots = BTreeMap::new();
    for (index, event) in events.iter().enumerate() {
        if event.resource_type != "GMEvent" || event.resource_version != "2.0" {
            continue;
        }
        // rule-source: gamemaker/collision-target scan
        let target = match event.event_type {
            4 => {
                let Some(target) = event
                    .collision_object_id
                    .as_ref()
                    .filter(|id| !id.name.is_empty() && !id.path.is_empty())
                else {
                    report(
                        TARGET,
                        format!("eventList[{index}] has no collision object"),
                        "Select a collision target or remove the stale event.",
                    );
                    continue;
                };
                Some(target)
            }
            // Create, Step and Draw. Do not infer identities for other event families.
            0 | 3 | 8 if event.collision_object_id.is_none() => None,
            _ => continue,
        };
        // rule-source: gamemaker/duplicate-event scan
        let first = slots
            .entry((event.event_type, event.event_num, target))
            .or_insert(index);
        if *first != index {
            report(
                DUPLICATE,
                format!("eventList[{index}] repeats the event slot at eventList[{first}]"),
                "Reconcile the two event declarations and preserve the intended handler.",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lintpile_core::{FileInput, Linter, LintpileConfig};

    const GAME: &str = r#"{
        "resourceType":"GMProject", "resourceVersion":"2.0",
        "note":"escaped \" and ,} and ,] and \\",
        "resources":[
            {"id":{"name":"Start","path":"rooms/Start.yy",},},
            {"id":{"name":"End","path":"rooms/End.yy"}},
        ],
        "RoomOrderNodes":[{"roomId":{"name":"Start","path":"rooms/Start.yy"},},],
    }"#;

    fn findings(path: &str, text: &str) -> Vec<Diagnostic> {
        let ctx = FileContext::from_bytes(path.into(), path.into(), text.as_bytes().to_vec());
        let config = LintpileConfig::default();
        if path.ends_with("json") {
            return GameMakerLinter.check_file(&ctx, &config);
        }
        assert_eq!(
            GameMakerLinter.file_input(&ctx.rel_path, &config),
            FileInput::Text
        );
        GameMakerLinter.check_file(&ctx, &config)
    }

    #[test]
    fn object_events_are_local_and_target_sensitive() {
        let collision = r#"{"resourceType":"GMEvent","resourceVersion":"2.0","eventType":4,"eventNum":0,"collisionObjectId":{"name":"Rock","path":"objects/Rock/Rock.yy",},}"#;
        let step = r#"{"resourceType":"GMEvent","resourceVersion":"2.0","eventType":3,"eventNum":0,"collisionObjectId":null,}"#;
        let game = format!(
            r#"{{"resourceType":"GMObject","resourceVersion":"2.0","name":"Ship","parentObjectId":{{"name":"Base","path":"objects/Base/Base.yy"}},"eventList":[{collision},{},{step},{},],}}"#,
            collision.replace("Rock", "Moon"),
            step.replace("Num\":0", "Num\":1")
        );
        let run = |s: &str| {
            findings("src/objects/Ship/Ship.yy", s)
                .into_iter()
                .map(|d| d.rule_id)
                .collect::<Vec<_>>()
        };
        assert_eq!(run(&game), Vec::<String>::new());
        assert_eq!(run(&game.replace("Moon", "Rock")), [DUPLICATE]);
        assert_eq!(run(&game.replace("Num\":1", "Num\":0")), [DUPLICATE]);
        assert_eq!(run(&game.replace("Base", "Ship")), [PARENT]);
        assert_eq!(run(&game.replace("Type\":3", "Type\":4")), [TARGET, TARGET]);
        assert_eq!(
            run(&game.replace("Moon", "Rock").replace("GMObject", "GMSprite")),
            Vec::<String>::new()
        );
        assert_eq!(
            run(&game.replace("Moon", "Rock").replace("2.0", "3.0")),
            Vec::<String>::new()
        );
    }

    #[test]
    fn gamemaker_resource_paths_are_project_local() {
        assert_eq!(findings("demo.yyp", GAME), Vec::new());
        for path in ["rooms/Start.yy", "rooms/start.yy", r"rooms/\u0053tart.yy"] {
            let changed = GAME.replace("rooms/End.yy", path);
            let result = findings("demo.YYP", &changed);
            assert_eq!(result.len(), 1);
            assert_eq!(result[0].rule_id, COLLISION);
            assert!(result[0].message.contains("resources[1]"));
            assert_eq!(result[0].location, Location::file("demo.YYP"));
            assert_eq!(result[0].confidence, Confidence::High);
            assert_eq!(findings("demo.json", &changed), Vec::new());
        }
    }

    #[test]
    fn gamemaker_room_order_needs_one_exact_pair() {
        for path in ["rooms/End.yy", "rooms/start.yy", "rooms/Gone.yy"] {
            let (resources, order) = GAME.split_once("RoomOrderNodes").unwrap();
            let changed = format!(
                "{resources}RoomOrderNodes{}",
                order.replace("rooms/Start.yy", path)
            );
            let result = findings("demo.yyp", &changed);
            assert_eq!(result.len(), 1);
            assert_eq!(result[0].rule_id, ROOM);
            assert!(result[0].message.contains("RoomOrderNodes[0]"));
        }
    }

    #[test]
    fn gamemaker_skip_unknown_or_incomplete_manifests() {
        let conflict = GAME.replace("rooms/End.yy", "rooms/start.yy");
        for text in [
            conflict.replace("2.0", "3.0"),
            conflict.replace("GMProject", "GMObject"),
            conflict.replace("\"resources\":", "\"resources\":[],\"resources\":"),
            conflict.replace("\"note\":", "\"bad\":[,],\"note\":"),
            conflict.replace("\"id\":", "\"missing\":"),
        ] {
            assert_eq!(findings("demo.yyp", &text), Vec::new());
        }
    }
}
