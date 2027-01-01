//! Manifest-local `GameMaker` checks. Never infer disk presence from a scoped scan.
use super::{rule_meta, LINTER_NAME};
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, Location, RuleCategory, RuleMaturity, RuleMetadata,
    Severity,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const COLLISION: &str = "files/gamemaker-resource-collision";
const ROOM: &str = "files/gamemaker-room-order";

pub(super) fn metadata() -> [RuleMetadata; 2] {
    [
        (COLLISION, "GameMaker resource path collision", "Reports repeated resource paths, including ASCII case collisions, in GameMaker 2.0 manifests."),
        (ROOM, "GameMaker room order mismatch", "Checks room order names and paths against declared resources in GameMaker 2.0 manifests."),
    ].map(|(id, name, description)| RuleMetadata {
        maturity: RuleMaturity::Preview,
        docs_url: Some("https://github.com/guykisel/lintpile/blob/main/docs/game-dsls.md#gamemaker".into()),
        ..rule_meta(id, name, description, Severity::Warning, RuleCategory::Correctness, false, &["files", "gamemaker"])
    })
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
fn parse(text: &str) -> Option<Project> {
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
    let project: Project = serde_json::from_slice(&bytes).ok()?;
    (project.kind == "GMProject" && project.version == "2.0").then_some(project)
}

pub(super) fn is_project(path: &camino::Utf8Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yyp"))
}

pub(super) fn check(ctx: &FileContext, diags: &mut Vec<Diagnostic>) {
    if !is_project(&ctx.rel_path) {
        return;
    }
    let Some(project) = ctx.text().and_then(parse) else {
        return;
    };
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
    let mut paths = BTreeMap::new();
    let mut assets = BTreeSet::new();
    // rule-source: files/gamemaker-resource-collision scan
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
    // rule-source: files/gamemaker-room-order scan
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tests::ctx_from, FilesLinter};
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
        let ctx = ctx_from(path, text.as_bytes());
        let config = LintpileConfig::default();
        assert_eq!(
            FilesLinter.file_input(&ctx.rel_path, &config),
            FileInput::Text
        );
        FilesLinter
            .check_file(&ctx, &config)
            .into_iter()
            .filter(|d| d.rule_id.starts_with("files/gamemaker-"))
            .collect()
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
