//! Snapshot, literal-call and bounded edit operations shared by project-owned ID checks.
use ast_grep_core::{tree_sitter::StrDoc, Node};
use ast_grep_language::SupportLang;
use camino::Utf8Path;
use lintpile_core::{LintpileConfig, Location, WorkspaceContext, WorkspaceFileSummary};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn valid_name(s: &str, allow_dollar: bool) -> bool {
    !s.is_empty()
        && s.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_alphabetic()
                || b == b'_'
                || (allow_dollar && b == b'$')
                || (i > 0 && b.is_ascii_digit())
        })
}

pub(super) fn read(
    ctx: &WorkspaceContext,
    file: &WorkspaceFileSummary,
    cfg: &LintpileConfig,
) -> Option<String> {
    if file.is_binary
        || file.metadata.is_symlink
        || file.metadata.size > cfg.workspace.max_text_read_bytes
    {
        return None;
    }
    let bytes = ctx
        .fs
        .read_prefix(&file.rel_path, file.size.checked_add(1)?)
        .ok()?;
    if bytes.len() != file.size || bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

// Walk the parsed chain, not the source spelling: whitespace and comments
// are immaterial, but calls, subscripts and extra qualifiers are not.
pub(super) fn matches_api(function: &Node<'_, StrDoc<SupportLang>>, api: &str) -> bool {
    let mut node = function.clone();
    let mut path = api;
    while let Some((prefix, name)) = path.rsplit_once('.') {
        let field = match node.kind().as_ref() {
            "member_expression" => "property",
            "attribute" => "attribute",
            _ => return false,
        };
        if node
            .field(field)
            .is_none_or(|property| property.text() != name)
        {
            return false;
        }
        let Some(object) = node.field("object") else {
            return false;
        };
        node = object;
        path = prefix;
    }
    matches!(node.kind().as_ref(), "identifier" | "this") && node.text() == path
}

pub(super) fn candidates<'a>(
    reads: &'a BTreeMap<String, Vec<Location>>,
    writes: &'a BTreeMap<String, Location>,
) -> BTreeMap<&'a str, BTreeSet<&'a str>> {
    let mut candidates = BTreeMap::<&str, BTreeSet<&str>>::new();
    for read in reads.keys() {
        variants(read, |variant| {
            if let Some((write, _)) = writes.get_key_value(variant) {
                candidates.entry(read).or_default().insert(write);
            }
        });
    }
    // Probe both directions to find missing as well as extra letters.
    for write in writes.keys() {
        variants(write, |variant| {
            if let Some((read, _)) = reads.get_key_value(variant) {
                candidates.entry(read).or_default().insert(write);
            }
        });
    }
    candidates
}

pub(super) fn literal(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2
        && matches!(bytes[0], b'\'' | b'"')
        && bytes.first() == bytes.last()
        && !text[1..text.len() - 1].contains(['\\', '\'', '"'])
}

// Bound work per key; do not conflate numbered variants or word boundaries.
fn variants(key: &str, mut visit: impl FnMut(&str)) {
    if !key.is_ascii() || !(8..=64).contains(&key.len()) {
        return;
    }
    let bytes = key.as_bytes();
    for i in 0..bytes.len() - 1 {
        if !bytes[i].is_ascii_alphabetic() || !bytes[i + 1].is_ascii_alphabetic() {
            continue;
        }
        let mut candidate = key.to_owned();
        let removed = candidate.remove(i);
        if i > 0 && bytes[i - 1].is_ascii_alphabetic() {
            visit(&candidate);
        }
        if bytes[i] != bytes[i + 1] {
            candidate.insert(i + 1, removed);
            visit(&candidate);
        }
    }
}

pub(super) fn valid_path(path: &str, extensions: &[&str]) -> bool {
    !path.contains([':', '\\', '*', '?', '[', ']'])
        && !path.split('/').any(|p| matches!(p, "" | "." | ".."))
        && Utf8Path::new(path)
            .extension()
            .is_some_and(|ext| extensions.contains(&ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spelling_pairs_keep_both_directions_and_ties_for_callers() {
        let reads = [
            "jump_haevy",
            "harbour_flag",
            "harbor_flag",
            "chapter_01",
            "unrelated",
        ]
        .map(|key| (key.to_owned(), Vec::new()))
        .into();
        let writes = [
            "jump_heavy",
            "jump_haevyy",
            "harbor_flag",
            "harbour_flag",
            "chapter_02",
        ]
        .map(|key| (key.to_owned(), Location::file("catalog")))
        .into();
        assert_eq!(
            candidates(&reads, &writes),
            BTreeMap::from([
                ("jump_haevy", BTreeSet::from(["jump_heavy", "jump_haevyy"])),
                ("harbour_flag", BTreeSet::from(["harbor_flag"])),
                ("harbor_flag", BTreeSet::from(["harbour_flag"])),
            ])
        );
    }
}
