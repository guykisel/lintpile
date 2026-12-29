//! Project-defined literal state APIs. Names are contracts, not inferred bindings.
use std::collections::{BTreeMap, BTreeSet};

use crate::literal_ids::{candidates, script_language, valid_name};
use anyhow::{ensure, Result};
use ast_grep_language::LanguageExt;
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    config::StateKeysConfig, Confidence, Diagnostic, FileContext, LineIndex, Linter,
    LintpileConfig, Location, RuleCategory, RuleMetadata, Severity, WorkspaceContext,
};
use lintpile_syntax::script::{ScriptCall, StringArgument};

const NAME: &str = "state-keys";
const ID: &str = "state-keys/possible-typo";

pub struct StateKeysLinter {
    sources: BTreeSet<Utf8PathBuf>,
}

impl StateKeysLinter {
    pub fn new(cfg: &LintpileConfig) -> Result<Self> {
        let mut sources = BTreeSet::new();
        if cfg.linters.yaml.enabled && cfg.effective_severity(ID, Severity::Warning).is_some() {
            for (name, spec) in &cfg.linters.state_keys {
                ensure!(
                    valid_name(name, false)
                        && !spec.sources.is_empty()
                        && !spec.readers.is_empty()
                        && !spec.writers.is_empty(),
                    "linters.state_keys requires an ASCII identifier and nonempty sources, readers and writers"
                );
                for function in spec.readers.iter().chain(&spec.writers) {
                    ensure!(function.split('.').all(|part| valid_name(part, true)),
                        "linters.state_keys.{name}: expected a bare or dotted function name, got {function:?}");
                }
                let mut seen = BTreeSet::new();
                for path in &spec.sources {
                    ensure!(
                        seen.insert(Utf8Path::new(path)),
                        "linters.state_keys.{name}: duplicate source {path:?}"
                    );
                    ensure!(script_language(path).is_some(),
                        "linters.state_keys.{name}: expected a literal project-relative .py or .js source, got {path:?}");
                    sources.insert(Utf8PathBuf::from(path));
                }
            }
        }
        Ok(Self { sources })
    }
}

impl Linter for StateKeysLinter {
    fn name(&self) -> &'static str {
        NAME
    }

    fn rules(&self) -> Vec<RuleMetadata> {
        vec![RuleMetadata {
            id: ID.into(),
            linter: NAME.into(),
            name: "Possible state key typo".into(),
            description: "A key read without an exact writer resembles one written key in the declared sources.".into(),
            default_severity: Severity::Warning,
            category: RuleCategory::Correctness,
            confidence: Confidence::Medium,
            fixable: false,
            tags: vec!["state".into(), "cross-file".into()],
            requires: BTreeMap::new(),
            docs_url: None,
        }]
    }

    fn is_workspace_manifest(&self, path: &Utf8Path) -> bool {
        self.sources.contains(path)
    }

    fn expects_source(&self, path: &Utf8Path, _: &LintpileConfig) -> bool {
        self.is_workspace_manifest(path)
    }

    fn check_file(&self, _: &FileContext, _: &LintpileConfig) -> Vec<Diagnostic> {
        Vec::new()
    }

    fn check_workspace(&self, ctx: &WorkspaceContext, cfg: &LintpileConfig) -> Vec<Diagnostic> {
        self.check_inventories(ctx, cfg, |_| true)
    }

    fn check_workspace_changes(
        &self,
        ctx: &WorkspaceContext,
        config: &LintpileConfig,
        selected: &BTreeSet<&Utf8Path>,
    ) -> Option<Vec<Diagnostic>> {
        // A removed exact writer leaves no location in the current snapshot.
        Some(self.check_inventories(ctx, config, |spec| {
            spec.sources
                .iter()
                .any(|path| selected.contains(Utf8Path::new(path)))
        }))
    }
}

impl StateKeysLinter {
    fn check_inventories(
        &self,
        ctx: &WorkspaceContext,
        cfg: &LintpileConfig,
        include: impl Fn(&StateKeysConfig) -> bool,
    ) -> Vec<Diagnostic> {
        if self.sources.is_empty() {
            return Vec::new();
        }
        let files: BTreeMap<_, _> = ctx
            .files
            .iter()
            .filter(|f| self.is_workspace_manifest(&f.rel_path))
            .map(|f| (f.rel_path.as_path(), f))
            .collect();
        let mut out = Vec::new();
        for (name, spec) in &cfg.linters.state_keys {
            if !include(spec) {
                continue;
            }
            let mut facts = Facts::default();
            // Never infer a missing writer from partial input.
            let complete = spec.sources.iter().all(|p| {
                files
                    .get(Utf8Path::new(p))
                    .and_then(|f| ctx.read_text(f, cfg))
                    .is_some_and(|text| facts.collect(spec, Utf8Path::new(p), &text))
            });
            if complete {
                facts.report(name, spec, &mut out);
            }
        }
        out
    }
}

// Both reads and writes must qualify before looking for nearby spellings.
const STATE_KEY_BYTES: std::ops::RangeInclusive<usize> = 8..=64;

fn eligible_key(key: &str) -> bool {
    STATE_KEY_BYTES.contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_:-. ".contains(&b))
}

#[derive(Default)]
struct Facts {
    reads: BTreeMap<String, Vec<Location>>,
    // Match spellings once, but keep every writer file for scoped checks.
    writes: BTreeMap<String, BTreeMap<Utf8PathBuf, Location>>,
}

impl Facts {
    fn collect(&mut self, spec: &StateKeysConfig, path: &Utf8Path, text: &str) -> bool {
        let Some(lang) = script_language(path.as_str()) else {
            return false;
        };
        let tree = lang.ast_grep(text);
        let index = LineIndex::new(text);
        for node in tree.root().dfs() {
            if node.is_error() || node.is_missing() {
                return false;
            }
            let Some(call) = ScriptCall::from_node(node) else {
                continue;
            };
            let writer = spec.writers.iter().any(|w| call.matches_api(w));
            let reader = spec.readers.iter().any(|r| call.matches_api(r));
            if !writer && !reader {
                continue;
            }
            let StringArgument::Plain { content: span, .. } = call.string_argument(0) else {
                if writer {
                    return false;
                }
                continue;
            };
            let key = &text[span.start..span.end];
            if !eligible_key(key) {
                continue;
            }
            let location = Location::file(path.to_owned())
                .with_span(span, Some(index.line_col(text, span.start)));
            if reader {
                self.reads
                    .entry(key.to_owned())
                    .or_default()
                    .push(location.clone());
            }
            if writer {
                self.writes
                    .entry(key.to_owned())
                    .or_default()
                    .entry(path.to_owned())
                    .or_insert(location);
            }
        }
        true
    }

    // rule-source: state-keys/possible-typo edits
    fn report(self, name: &str, spec: &StateKeysConfig, out: &mut Vec<Diagnostic>) {
        let candidates = candidates(&self.reads, &self.writes);
        for (read, matches) in candidates {
            if matches.len() != 1
                || self.writes.contains_key(read)
                || spec.external_keys.iter().any(|key| key == read)
            {
                continue;
            }
            let Some(write) = matches.first() else {
                continue;
            };
            for location in &self.reads[read] {
                let mut issue = Diagnostic::new(
                    ID,
                    NAME,
                    Severity::Warning,
                    format!("No declared writer for `{read}` in `{name}`. Did you mean `{write}`?"),
                    location.clone(),
                )
                .with_confidence(Confidence::Medium);
                for source in self.writes[*write].values() {
                    issue = issue.with_related(source.clone(), "Similar key written here");
                }
                out.push(issue);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lintpile_test_support::workspace;

    #[test]
    fn state_key_inventory_has_its_own_alphabet_and_byte_limits() {
        for (length, expected) in [(7, false), (8, true), (64, true), (65, false)] {
            assert_eq!(eligible_key(&"a".repeat(length)), expected, "{length}");
        }
        assert!(eligible_key("aZ0_:-. "));
        assert!(!eligible_key("éabcdef"));
        assert!(!eligible_key("item/123"));
    }

    #[test]
    fn state_keys_require_complete_snapshot_bytes() -> Result<()> {
        let path = "achievements.js";
        let source = b"grant('chapter_aldor'); earned('chapter_aldro');";
        let mut cfg = LintpileConfig::default();
        cfg.linters.state_keys.insert(
            "badges".into(),
            StateKeysConfig {
                sources: vec![path.into()],
                readers: vec!["earned".into()],
                writers: vec!["grant".into()],
                external_keys: Vec::new(),
            },
        );
        let linter = StateKeysLinter::new(&cfg)?;
        let mut ctx = workspace([(path, source.to_vec())]);
        assert_eq!(linter.check_workspace(&ctx, &cfg).len(), 1);
        ctx.files[0].metadata.is_symlink = true;
        assert_eq!(linter.check_workspace(&ctx, &cfg).len(), 0);
        ctx.files[0].metadata.is_symlink = false;
        ctx.files[0].size -= 1;
        assert_eq!(linter.check_workspace(&ctx, &cfg).len(), 0);
        ctx.files[0].size += 1;
        cfg.workspace.max_text_read_bytes = source.len() as u64 - 1;
        assert_eq!(linter.check_workspace(&ctx, &cfg).len(), 0);
        Ok(())
    }
}
