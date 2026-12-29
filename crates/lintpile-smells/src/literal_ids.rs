//! Snapshot and bounded edit operations shared by project-owned ID checks.
use ast_grep_language::SupportLang;
use camino::Utf8Path;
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

/// Return all nearby spellings, independent of the evidence stored for each key.
pub(super) fn candidates<'a, R, W>(
    reads: &'a BTreeMap<String, R>,
    writes: &'a BTreeMap<String, W>,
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

// Only the spelling we edit is bounded. Deleting a letter can produce a
// seven-byte lookup, even though we never generate edits from that key.
const EDIT_SOURCE_BYTES: std::ops::RangeInclusive<usize> = 8..=64;

// Do not conflate numbered variants or word boundaries.
fn variants(key: &str, mut visit: impl FnMut(&str)) {
    if !key.is_ascii() || !EDIT_SOURCE_BYTES.contains(&key.len()) {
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

pub(super) fn literal_extension(path: &str) -> Option<&str> {
    if path.contains([':', '\\', '*', '?', '[', ']'])
        || path.split('/').any(|p| matches!(p, "" | "." | ".."))
    {
        return None;
    }
    Utf8Path::new(path).extension()
}

// Configured API calls intentionally support fewer languages than file detection.
pub(super) fn script_language(path: &str) -> Option<SupportLang> {
    match literal_extension(path)? {
        "py" => Some(SupportLang::Python),
        "js" => Some(SupportLang::JavaScript),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_scripts_require_literal_paths_and_exact_extensions() {
        assert_eq!(script_language("game/menu.py"), Some(SupportLang::Python));
        assert_eq!(script_language("ui/menu.js"), Some(SupportLang::JavaScript));
        for path in [
            "menu.PY",
            "menu.JS",
            "menu.ts",
            "menu.json",
            "menu",
            ".py",
            "game/../menu.py",
            "./menu.js",
            "/menu.py",
            "game//menu.js",
            "C:menu.py",
            r"game\menu.js",
            "*.py",
            "menu?.js",
            "[ab].py",
            "menu].js",
        ] {
            assert_eq!(script_language(path), None, "{path}");
        }
    }

    #[test]
    fn edit_budget_applies_to_the_source_in_either_direction() {
        let long = "abcdefgh".repeat(8);
        let swapped = long.replacen("bc", "cb", 1);
        let extra = long.replacen('b', "bb", 1);
        for (left, right, nearby) in [
            ("abcdefg", "acbdefg", false),
            ("abcdefgh", "acbdefgh", true),
            ("abcdefgh", "acdefgh", true),
            (&long, &swapped, true),
            (&long, &extra, false),
            ("éabcdef", "ébacdef", false),
            ("level_01", "level_10", false),
        ] {
            for (read, write) in [(left, right), (right, left)] {
                let reads = BTreeMap::from([(read.to_owned(), read.len())]);
                let writes = BTreeMap::from([(write.to_owned(), write.len())]);
                let expected = if nearby {
                    BTreeMap::from([(read, BTreeSet::from([write]))])
                } else {
                    BTreeMap::new()
                };
                assert_eq!(candidates(&reads, &writes), expected, "{read} -> {write}");
            }
        }
    }

    #[test]
    fn spelling_pairs_keep_both_directions_and_ties_for_callers() {
        let reads = [
            "jump_haevy",
            "harbour_flag",
            "harbor_flag",
            "chapter_01",
            "unrelated",
        ]
        .map(|key| (key.to_owned(), key.len()))
        .into();
        let writes = [
            "jump_heavy",
            "jump_haevyy",
            "harbor_flag",
            "harbour_flag",
            "chapter_02",
        ]
        .map(|key| (key.to_owned(), key.len()))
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
