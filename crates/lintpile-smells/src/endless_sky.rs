//! Dialogue checks for one explicitly enumerated Endless Sky content set.
mod choices;
mod data;

use camino::{Utf8Path, Utf8PathBuf};
use data::{Data, Row};
use lintpile_core::{
    config::EndlessSkyConfig, Confidence, Diagnostic, FileContext, Hint, Linter, LintpileConfig,
    Location, RuleCategory, RuleMetadata, Severity, WorkspaceContext,
};
use std::collections::{BTreeMap, BTreeSet};

const NAME: &str = "endless-sky";
const ID: &str = "endless-sky/condition-key-mismatch";

pub struct EndlessSkyLinter {
    sources: BTreeSet<Utf8PathBuf>,
    keys: bool,
    choices: bool,
}

impl EndlessSkyLinter {
    pub fn new(cfg: &LintpileConfig) -> Self {
        let enabled = cfg.linters.yaml.enabled
            && cfg.targets.get(NAME).is_some_and(|v| {
                matches!(v.as_str(), "0.11")
                    || v.strip_prefix("0.11.")
                        .is_some_and(|p| p.parse::<u32>().is_ok())
            });
        let keys = enabled
            && cfg.effective_severity(ID, Severity::Warning).is_some()
            && cfg
                .linters
                .endless_sky
                .as_ref()
                .is_some_and(|c| c.condition_prefixes.iter().any(|p| !p.is_empty()));
        let choices = enabled
            && cfg
                .effective_severity(choices::ID, Severity::Warning)
                .is_some();
        let sources = cfg
            .linters
            .endless_sky
            .iter()
            .filter(|_| keys || choices)
            .flat_map(|c| c.sources.iter())
            .map(Utf8PathBuf::from)
            .collect();
        Self {
            sources,
            keys,
            choices,
        }
    }
}

impl Linter for EndlessSkyLinter {
    fn name(&self) -> &'static str {
        NAME
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        let keys=RuleMetadata {
            id: ID.into(),
            linter: NAME.into(),
            name: "Possible dialogue condition typo".into(),
            description: "A branch checks an unrecognized key close to a literal assignment in the declared content set.".into(),
            default_severity: Severity::Warning,
            category: RuleCategory::Correctness,
            confidence: Confidence::Medium,
            fixable: false,
            tags: vec![NAME.into(), "dialogue".into()],
            requires: BTreeMap::from([(NAME.into(), ">=0.11, <0.12".into())]),
            docs_url: None,
        };
        vec![keys, choices::metadata()]
    }

    fn is_workspace_manifest(&self, path: &Utf8Path) -> bool {
        self.keys && self.sources.contains(path)
    }

    fn expects_source(&self, path: &Utf8Path, _: &LintpileConfig) -> bool {
        self.sources.contains(path)
    }

    fn check_file(&self, ctx: &FileContext, cfg: &LintpileConfig) -> Vec<Diagnostic> {
        if !self.choices || !self.sources.contains(&ctx.rel_path) || ctx.metadata.is_symlink {
            return vec![];
        }
        let (Some(text), Some(policy)) = (ctx.text(), cfg.linters.endless_sky.as_ref()) else {
            return vec![];
        };
        let Some(data) = Data::parse(&ctx.rel_path, text) else {
            return vec![];
        };
        choices::check(&data, policy)
    }

    fn check_workspace(&self, ctx: &WorkspaceContext, cfg: &LintpileConfig) -> Vec<Diagnostic> {
        let Some(policy) = &cfg.linters.endless_sky else {
            return vec![];
        };
        if !self.keys || self.sources.is_empty() {
            return vec![];
        }
        let mut facts = Facts::default();
        let mut seen = BTreeSet::new();
        for file in ctx
            .files
            .iter()
            .filter(|f| self.is_workspace_manifest(&f.rel_path))
        {
            if file.is_binary
                || file.metadata.is_symlink
                || file.metadata.size > cfg.workspace.max_text_read_bytes
            {
                return vec![];
            }
            let Ok(bytes) = ctx
                .fs
                .read_prefix(&file.rel_path, file.size.saturating_add(1))
            else {
                return vec![];
            };
            if bytes.len() != file.size || bytes.contains(&0) {
                return vec![];
            }
            let Ok(text) = std::str::from_utf8(&bytes) else {
                return vec![];
            };
            let Some(data) = Data::parse(&file.rel_path, text) else {
                return vec![];
            };
            facts.collect(&data, policy);
            seen.insert(&file.rel_path);
        }
        // No negative evidence from a filtered, missing or unreadable provider.
        if seen.len() != self.sources.len() {
            return vec![];
        }
        facts.report(policy)
    }
}

#[derive(Default)]
struct Facts {
    reads: BTreeMap<String, Vec<Location>>,
    writes: BTreeMap<String, Vec<Location>>,
    other: BTreeSet<String>,
}

fn in_conversation(data: &Data<'_>, row: &Row<'_>, kind: &str) -> bool {
    let Some(parent) = data.parent(row) else {
        return false;
    };
    let Some(dialogue) = data.parent(parent) else {
        return false;
    };
    parent.tokens.first() == Some(&kind) && is_conversation(data, dialogue)
}

fn is_conversation(data: &Data<'_>, dialogue: &Row<'_>) -> bool {
    if dialogue.tokens.first() != Some(&"conversation") {
        return false;
    }
    match data.parent(dialogue) {
        None => dialogue.tokens.len() == 2,
        Some(event) => {
            dialogue.tokens.len() == 1
                && event.tokens.first() == Some(&"on")
                && data.parent(event).is_some_and(|mission| {
                    mission.parent.is_none() && mission.tokens.first() == Some(&"mission")
                })
        }
    }
}

fn namespace<'a>(key: &str, policy: &'a EndlessSkyConfig) -> Option<&'a str> {
    policy
        .condition_prefixes
        .iter()
        .map(String::as_str)
        .filter(|p| !p.is_empty() && key.starts_with(p))
        .max_by_key(|p| p.len())
}

impl Facts {
    fn collect(&mut self, data: &Data<'_>, policy: &EndlessSkyConfig) {
        for row in &data.rows {
            let site = match row.tokens.as_slice() {
                ["has", key] if in_conversation(data, row, "branch") => {
                    Some((&mut self.reads, *key))
                }
                ["set", key] if in_conversation(data, row, "action") => {
                    Some((&mut self.writes, *key))
                }
                _ => None,
            };
            if let Some((index, key)) = site {
                if plain_key(key) && namespace(key, policy).is_some() {
                    index
                        .entry(key.into())
                        .or_default()
                        .push(data.location(row));
                }
            } else {
                // Unknown assignments, migrations or other references make a
                // missing-writer inference unsafe, even without a known set.
                for token in &row.tokens {
                    if namespace(token, policy).is_some() {
                        self.other.insert((*token).into());
                    }
                }
            }
        }
    }

    fn report(mut self, policy: &EndlessSkyConfig) -> Vec<Diagnostic> {
        self.other
            .extend(policy.external_conditions.iter().cloned());
        self.reads
            .retain(|k, _| !self.writes.contains_key(k) && !self.other.contains(k));
        let mut pairs: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for read in self.reads.keys() {
            shorter(read, |key| {
                if let Some((write, _)) = self.writes.get_key_value(key) {
                    pairs.entry(read).or_default().insert(write);
                }
            });
        }
        for write in self.writes.keys() {
            shorter(write, |key| {
                if let Some((read, _)) = self.reads.get_key_value(key) {
                    pairs.entry(read).or_default().insert(write);
                }
            });
        }
        let mut out = Vec::new();
        for (read, candidates) in pairs {
            if candidates.len() != 1 {
                continue;
            }
            let Some(&write) = candidates.first() else {
                continue;
            };
            let [site] = self.writes[write].as_slice() else {
                continue;
            };
            if namespace(read, policy) != namespace(write, policy)
                || policy.external_conditions.iter().any(|k| k == write)
            {
                continue;
            }
            for loc in &self.reads[read] {
                let message = format!(
                    "Branch checks `{read}`, but the declared data sets a similar key `{write}`"
                );
                out.push(
                    Diagnostic::new(ID, NAME, Severity::Warning, message, loc.clone())
                        .with_confidence(Confidence::Medium)
                        .with_related(site.clone(), "Possible intended assignment")
                        .with_hint(Hint::new("Verify the spelling and check plugin and saved-game providers before changing either key.")),
                );
            }
        }
        out
    }
}

// Skip substitutions and expressions. Restrict both sides of comparisons,
// not just the key from which we generate shorter spellings.
fn plain_key(key: &str) -> bool {
    key.len() <= 128
        && key.split_whitespace().count() >= 3
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b':' | b'-' | b'_'))
}

// Probe existing maps, not all pairs. Bound the cost of generating temporary
// spellings on long prose. Never treat a changed quest number as a typo.
fn shorter(key: &str, mut visit: impl FnMut(&str)) {
    debug_assert!(plain_key(key));
    let mut variant = String::with_capacity(key.len());
    for (i, b) in key.bytes().enumerate() {
        if b.is_ascii_alphabetic() {
            variant.clear();
            variant.push_str(&key[..i]);
            variant.push_str(&key[i + 1..]);
            visit(&variant);
        }
        if b == b' ' {
            if let Some((word, rest)) = key[i + 1..].split_once(' ') {
                if !word.is_empty() && word.bytes().all(|c| c.is_ascii_alphabetic()) {
                    variant.clear();
                    variant.push_str(&key[..=i]);
                    variant.push_str(rest);
                    visit(&variant);
                }
            }
        }
    }
    if let Some((_, word)) = key.rsplit_once(' ') {
        if word.bytes().all(|c| c.is_ascii_alphabetic()) {
            for n in 4..word.len() {
                visit(&key[..key.len() - word.len() + n]);
            }
        }
    }
}
