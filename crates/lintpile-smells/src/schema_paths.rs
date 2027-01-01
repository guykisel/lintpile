//! Recognize documentation positions, not every field named `description`.
use ast_grep_core::{tree_sitter::StrDoc, Node};
use ast_grep_language::SupportLang;
use lintpile_core::Span;
use std::collections::BTreeMap;

pub(super) type Json<'a> = Node<'a, StrDoc<SupportLang>>;

// Decode keys for escaped spellings and reject ambiguous objects. Keep values
// as syntax nodes: searching decoded text would lose offsets and mix duplicates.
pub(super) fn object<'a>(node: &Json<'a>) -> Option<BTreeMap<String, Json<'a>>> {
    if node.kind() != "object" {
        return None;
    }
    let mut fields = BTreeMap::new();
    for pair in node.children().filter(|n| n.kind() == "pair") {
        let key = serde_json::from_str::<String>(&pair.field("key")?.text()).ok()?;
        if fields.insert(key, pair.field("value")?).is_some() {
            return None;
        }
    }
    Some(fields)
}

fn dialect(value: &Json<'_>) -> bool {
    let Ok(uri) = serde_json::from_str::<String>(&value.text()) else {
        return false;
    };
    matches!(
        uri.strip_suffix('#').unwrap_or(&uri),
        "http://json-schema.org/draft-07/schema"
            | "https://json-schema.org/draft-07/schema"
            | "https://json-schema.org/draft/2019-09/schema"
            | "https://json-schema.org/draft/2020-12/schema"
    )
}

fn tool_input<'a>(tool: &Json<'a>) -> Option<Json<'a>> {
    let mut fields = object(tool)?;
    if fields.get("name")?.kind() != "string" {
        return None;
    }
    let input = fields.remove("inputSchema")?;
    let schema = object(&input)?;
    (schema.get("type")?.text() == "\"object\"" && schema.get("properties")?.kind() == "object")
        .then_some(input)
}

pub(super) fn descriptions(root: &Json<'_>, text: &str) -> Vec<Span> {
    // The grammar accepts multiple documents and recovers malformed input.
    if serde_json::from_str::<serde_json::Value>(text).is_err() || super::node_has_error(root) {
        return vec![];
    }
    let Some(top) = root.children().find(|n| n.kind() == "object") else {
        return vec![];
    };
    let Some(fields) = object(&top) else {
        return vec![];
    };
    let mut pending = Vec::new();
    if fields.get("$schema").is_some_and(dialect) {
        pending.push(top);
    } else if let Some(tools) = fields.get("tools").filter(|v| v.kind() == "array") {
        pending.extend(tools.children().filter_map(|tool| tool_input(&tool)));
    }
    let mut spans = Vec::new();
    while let Some(schema) = pending.pop() {
        let Some(fields) = object(&schema) else {
            continue;
        };
        if let Some(value) = fields.get("description").filter(|v| v.kind() == "string") {
            let range = value.range();
            spans.push(Span::new(range.start, range.end));
        }
        if let Some(properties) = fields.get("properties").and_then(object) {
            pending.extend(properties.into_values());
        }
    }
    spans.sort_unstable_by_key(|s| s.start);
    spans
}
