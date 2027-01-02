//! `GameMaker` checks over descriptors and observed project resources.
mod resources;
mod sidecars;
use jsonc_parser::{errors::ParseError, parse_to_serde_value, ParseOptions};
use lintpile_core::{
    Confidence, Diagnostic, FileContext, Hint, Linter, LintpileConfig, Location, RuleCategory,
    RuleMaturity, RuleMetadata, Severity, Span,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const LINTER_NAME: &str = "gamemaker";
const INVALID: &str = "gamemaker/invalid-descriptor";
const COLLISION: &str = "gamemaker/resource-collision";
const ROOM: &str = "gamemaker/room-order";

const DUPLICATE: &str = "gamemaker/duplicate-event";
const TARGET: &str = "gamemaker/collision-target";
const PARENT: &str = "gamemaker/self-parent";

fn descriptor(path: &camino::Utf8Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yyp") || ext.eq_ignore_ascii_case("yy"))
}

pub struct GameMakerLinter;

impl Linter for GameMakerLinter {
    fn name(&self) -> &'static str {
        LINTER_NAME
    }
    fn expects_source(&self, path: &camino::Utf8Path, _: &LintpileConfig) -> bool {
        descriptor(path)
    }
    fn workspace_only(&self, rule_id: &str) -> bool {
        matches!(rule_id, resources::NAME | resources::CASE | sidecars::RULE)
    }
    fn is_workspace_manifest(&self, path: &camino::Utf8Path) -> bool {
        descriptor(path) || sidecars::candidate(path)
    }
    fn needs_workspace_manifest(&self, path: &camino::Utf8Path, config: &LintpileConfig) -> bool {
        descriptor(path) && resources::active(config)
            || (sidecars::candidate(path) || sidecars::owner(path)) && sidecars::active(config)
    }
    fn check_workspace(
        &self,
        ctx: &lintpile_core::WorkspaceContext,
        config: &LintpileConfig,
    ) -> Vec<Diagnostic> {
        self.analyze_workspace(ctx, config).diagnostics
    }
    fn analyze_workspace(
        &self,
        ctx: &lintpile_core::WorkspaceContext,
        config: &LintpileConfig,
    ) -> lintpile_core::WorkspaceAnalysis {
        let mut result = resources::analyze(ctx, config);
        if sidecars::active(config) {
            sidecars::check(ctx, config, &mut result);
        }
        result
    }
    fn check_file(&self, ctx: &FileContext, config: &LintpileConfig) -> Vec<Diagnostic> {
        let mut diags = Vec::new();
        if !ctx.is_binary
            && self.expects_source(&ctx.rel_path, config)
            && let Some(text) = ctx.text()
            && let Err(error) = check(ctx, text, &mut diags)
        {
            // rule-source: gamemaker/invalid-descriptor scan
            let range = error.range();
            let location = ctx.location(Span::new(range.start, range.end));
            let message = format!("Cannot read GameMaker descriptor: {}", error.kind());
            diags.push(
                Diagnostic::new(INVALID, LINTER_NAME, Severity::Warning, message, location)
                    .with_category(RuleCategory::Correctness)
                    .with_confidence(Confidence::High)
                    .with_hint(Hint::new(
                        "Check the syntax and required fields before reviewing references.",
                    )),
            );
        }
        diags
    }
    fn rules(&self) -> Vec<RuleMetadata> {
        let rules = [
            (
                sidecars::RULE,
                "GameMaker event script without a matching declaration",
                "Checks observed event filenames against the owning object’s explicit event list.",
            ),
            (
                resources::NAME,
                "GameMaker resource name mismatch",
                "Compares a registered name with the descriptor at the exact project-relative path.",
            ),
            (
                resources::CASE,
                "GameMaker resource path case mismatch",
                "Reports a unique observed descriptor matching the registered name but differing in path case.",
            ),
            (
                INVALID,
                "Unreadable GameMaker descriptor",
                "Reports invalid JSONC or unreadable fields in supported GameMaker descriptors.",
            ),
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

// JSONC, not the parser's permissive JSON5 defaults. Deserialize directly so
// repeated schema keys cannot collapse to the last value in a map.
const YY: ParseOptions = ParseOptions {
    allow_comments: true,
    allow_trailing_commas: true,
    allow_loose_object_property_names: false,
    allow_missing_commas: false,
    allow_single_quoted_strings: false,
    allow_hexadecimal_numbers: false,
    allow_unary_plus_numbers: false,
    allow_bare_decimal_point_numbers: false,
    allow_non_finite_numbers: false,
    allow_extended_string_escapes: false,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Header {
    resource_type: Option<String>,
    resource_version: Option<String>,
}

// A failed typed read can also be a perfectly good sprite, room or newer
// format. Only retry on error; prefer a syntax error over a schema mismatch.
fn parse<T: serde::de::DeserializeOwned>(
    text: &str,
    expected: &str,
) -> Result<Option<T>, ParseError> {
    match parse_to_serde_value(text, &YY) {
        Ok(value) => Ok(Some(value)),
        Err(error) => {
            let header: Header = parse_to_serde_value(text, &YY)?;
            if header
                .resource_type
                .as_deref()
                .is_some_and(|kind| kind != expected)
                || header
                    .resource_version
                    .as_deref()
                    .is_some_and(|version| version != "2.0")
            {
                Ok(None)
            } else {
                Err(error)
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Object {
    resource_type: String,
    resource_version: String,
    name: String,
    parent_object_id: Option<Asset>,
    #[serde(default, deserialize_with = "present_events")]
    event_list: Option<Vec<Handler>>,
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

// Missing is not an empty list. A present null remains a schema error.
fn present_events<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<Handler>>, D::Error> {
    Vec::deserialize(d).map(Some)
}

fn check(ctx: &FileContext, text: &str, diags: &mut Vec<Diagnostic>) -> Result<(), ParseError> {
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
        // Bison grammars also use .yy. Avoid diagnosing non-JSON sources.
        if !text
            .trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
            .starts_with(['{', '/'])
            || !text.contains("\"resourceType\"") && !text.contains("\"$GM")
        {
            return Ok(());
        }
        let Some(object) = parse::<Object>(text, "GMObject")? else {
            return Ok(());
        };
        if object.resource_type != "GMObject" || object.resource_version != "2.0" {
            return Ok(());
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
        if let Some(events) = object.event_list {
            check_events(&events, report);
        }
        return Ok(());
    }
    let Some(project) = parse::<Project>(text, "GMProject")? else {
        return Ok(());
    };
    if project.kind != "GMProject" || project.version != "2.0" {
        return Ok(());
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
    Ok(())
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
                        "Check the intended collision target in GameMaker, including possible self-collisions.",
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
    fn gamemaker_skip_unknown_formats() {
        let conflict = GAME.replace("rooms/End.yy", "rooms/start.yy");
        for text in [
            conflict.replace("2.0", "3.0"),
            conflict.replace("GMProject", "GMObject"),
        ] {
            assert_eq!(findings("demo.yyp", &text), Vec::new());
        }
    }

    #[test]
    fn invalid_descriptors_do_not_emit_partial_semantic_findings() {
        let conflict = GAME.replace("rooms/End.yy", "rooms/start.yy");
        for text in [
            conflict.replace("\"resources\":", "\"resources\":[],\"resources\":"),
            conflict.replace("\"note\":", "\"bad\":[,],\"note\":"),
            conflict.replace("\"note\":", "'note':"),
            conflict.replace("\"note\":", "\"bad\":0x1,\"note\":"),
            conflict.replace("\"note\":", "\"bad\":1 \"note\":"),
            conflict.replace("\"id\":", "\"missing\":"),
        ] {
            let result = findings("demo.yyp", &text);
            assert_eq!(result.len(), 1, "{result:?}");
            assert_eq!(result[0].rule_id, INVALID);
            assert!(result[0].location.span.is_some());
        }
    }

    #[test]
    fn jsonc_preserves_source_coordinates_and_skips_other_formats() {
        let prefix = "\u{feff}/* café ,} */\r\n";
        let valid = format!("{prefix}{}", GAME.replace("rooms/End.yy", "rooms/start.yy"));
        assert_eq!(findings("demo.yyp", &valid)[0].rule_id, COLLISION);
        let invalid = format!("{prefix}{{unquoted:1}}");
        let result = findings("demo.yyp", &invalid);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].rule_id, INVALID);
        let loc = &result[0].location;
        assert_eq!(loc.span.unwrap().start, prefix.len() + 1);
        assert_eq!(loc.line_col.unwrap().line, 2);
        assert_eq!(
            findings(
                "other.yy",
                r#"{"resourceType":"GMSprite","resourceVersion":"2.0"}"#
            ),
            Vec::new()
        );
        assert_eq!(findings("grammar.yy", "%token NUMBER\n%%"), Vec::new());
        let broken = r#"{"resourceType":"GMObject","resourceVersion":"2.0","name":"O","eventList":[],"bad":,}"#;
        assert_eq!(findings("O.yy", broken)[0].rule_id, INVALID);
    }
}
