//! Snapshot and bounded edit operations shared by project-owned ID checks.
use ast_grep_language::SupportLang;
use camino::{Utf8Path, Utf8PathBuf};
pub(super) use lintpile_core::symbols::is_ascii_identifier as valid_name;
use lintpile_core::{LintpileConfig, Severity};
use std::collections::{BTreeMap, BTreeSet};

/// Direct membership only: sharing a companion does not select another namespace.
#[derive(Default)]
pub(super) struct Inventories {
    groups: BTreeMap<String, BTreeSet<Utf8PathBuf>>,
    paths: BTreeSet<Utf8PathBuf>,
}

impl Inventories {
    pub fn insert(&mut self, name: &str, path: &str) {
        self.groups
            .entry(name.to_owned())
            .or_default()
            .insert(path.into());
        self.paths.insert(path.into());
    }

    pub fn contains(&self, path: &Utf8Path) -> bool {
        self.paths.contains(path)
    }

    pub fn includes(&self, name: &str) -> bool {
        self.groups.contains_key(name)
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    pub fn select(&self, selected: &dyn Fn(&Utf8Path) -> bool) -> Option<Self> {
        let active: Vec<_> = self
            .groups
            .iter()
            .filter(|(_, paths)| paths.iter().any(|path| selected(path)))
            .collect();
        if active.len() == self.groups.len() {
            return None;
        }
        let mut subset = Self::default();
        for (name, paths) in active {
            subset.paths.extend(paths.iter().cloned());
            subset.groups.insert(name.clone(), paths.clone());
        }
        Some(subset)
    }
}

/// One inventory serves all its outputs, including those downgraded to hints.
pub(super) fn inventory_enabled(
    cfg: &LintpileConfig,
    ids: impl IntoIterator<Item = &'static str>,
) -> bool {
    cfg.linters.yaml.enabled
        && ids
            .into_iter()
            .any(|id| cfg.effective_severity(id, Severity::Warning).is_some())
}

/// Include every configured caller of a source, even when only one rule runs
/// first. A changed vocabulary requests a different projection.
#[derive(Default)]
pub(super) struct ScriptApis<'a>(BTreeMap<&'a Utf8Path, BTreeSet<&'a str>>);

impl<'a> ScriptApis<'a> {
    pub fn new(cfg: &'a lintpile_core::LintpileConfig) -> Self {
        let mut index = Self::default();
        for spec in cfg.linters.identifiers.values() {
            for call in &spec.calls {
                index
                    .0
                    .entry(Utf8Path::new(&call.path))
                    .or_default()
                    .insert(&call.function);
            }
        }
        for spec in cfg.linters.state_keys.values() {
            for source in &spec.sources {
                index
                    .0
                    .entry(Utf8Path::new(source))
                    .or_default()
                    .extend(spec.readers.iter().chain(&spec.writers).map(String::as_str));
            }
        }
        index
    }
    pub fn for_path(&self, path: &Utf8Path) -> Vec<&'a str> {
        self.0.get(path).into_iter().flatten().copied().collect()
    }
}

/// Return all nearby spellings, independent of the evidence stored for each key.
pub(super) fn candidates<'a, R, W>(
    reads: &'a BTreeMap<String, R>,
    writes: &'a BTreeMap<String, W>,
) -> BTreeMap<&'a str, BTreeSet<&'a str>> {
    let mut candidates = BTreeMap::<&str, BTreeSet<&str>>::new();
    // Only a deletion from a writer one byte longer can add a new match.
    // Swaps preserve both the byte length and eligibility of the edited pair.
    let mut writer_lengths = [false; *EDIT_SOURCE_BYTES.end() + 1];
    for read in reads.keys() {
        if let Some(needed) = writer_lengths.get_mut(read.len() + 1) {
            *needed = true;
        }
        variants(read, Edits::SwapsAndDeletions, |variant| {
            if let Some((write, _)) = writes.get_key_value(variant) {
                candidates.entry(read).or_default().insert(write);
            }
        });
    }
    for write in writes.keys() {
        if writer_lengths.get(write.len()) != Some(&true) {
            continue;
        }
        variants(write, Edits::Deletions, |variant| {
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

#[derive(Clone, Copy)]
enum Edits {
    SwapsAndDeletions,
    Deletions,
}

// Do not conflate numbered variants or word boundaries.
fn variants(key: &str, edits: Edits, mut visit: impl FnMut(&str)) {
    if !key.is_ascii() || !EDIT_SOURCE_BYTES.contains(&key.len()) {
        return;
    }
    let bytes = key.as_bytes();
    for i in 0..bytes.len() - 1 {
        if !bytes[i].is_ascii_alphabetic() || !bytes[i + 1].is_ascii_alphabetic() {
            continue;
        }
        let delete = i > 0 && bytes[i - 1].is_ascii_alphabetic();
        let swap = matches!(edits, Edits::SwapsAndDeletions) && bytes[i] != bytes[i + 1];
        if !delete && !swap {
            continue;
        }
        let mut candidate = key.to_owned();
        let removed = candidate.remove(i);
        if delete {
            visit(&candidate);
        }
        if swap {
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
    fn reverse_search_only_probes_deletions_inside_words() {
        let mut probes = Vec::new();
        variants("abc_xyzw", Edits::Deletions, |key| {
            probes.push(key.to_owned());
        });
        assert_eq!(probes, ["ac_xyzw", "abc_xzw", "abc_xyw"]);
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
            (&long, &long.replacen('b', "", 1), true),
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
