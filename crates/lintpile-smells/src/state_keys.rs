//! Project-defined literal state APIs. Names are contracts, not inferred bindings.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};
use ast_grep_core::{tree_sitter::StrDoc, Node};
use ast_grep_language::{LanguageExt, SupportLang};
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    config::StateKeysConfig, Confidence, Diagnostic, FileContext, LineIndex, Linter,
    LintpileConfig, Location, RuleCategory, RuleMetadata, Severity, Span, WorkspaceContext,
    WorkspaceFileSummary,
};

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
                    ensure!(!path.contains([':', '\\', '*', '?', '[', ']'])
                        && !path.split('/').any(|part| matches!(part, "" | "." | ".."))
                        && matches!(Utf8Path::new(path).extension(), Some("py" | "js")),
                        "linters.state_keys.{name}: expected a literal project-relative .py or .js source, got {path:?}");
                    sources.insert(Utf8PathBuf::from(path));
                }
            }
        }
        Ok(Self { sources })
    }
}

fn valid_name(s: &str, allow_dollar: bool) -> bool {
    !s.is_empty()
        && s.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_alphabetic()
                || b == b'_'
                || (allow_dollar && b == b'$')
                || (i > 0 && b.is_ascii_digit())
        })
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
            let mut facts = Facts::default();
            // Never infer a missing writer from partial input.
            let complete = spec.sources.iter().all(|p| {
                files
                    .get(Utf8Path::new(p))
                    .and_then(|f| read(ctx, f, cfg))
                    .is_some_and(|text| facts.collect(spec, Utf8Path::new(p), &text))
            });
            if complete {
                facts.report(name, spec, &mut out);
            }
        }
        out
    }
}

fn read(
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

#[derive(Default)]
struct Facts {
    reads: BTreeMap<String, Vec<Location>>,
    writes: BTreeMap<String, Location>,
}

// Walk the parsed chain, not the source spelling: whitespace and comments
// are immaterial, but calls, subscripts and extra qualifiers are not.
fn matches_api(function: &Node<'_, StrDoc<SupportLang>>, api: &str) -> bool {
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

impl Facts {
    fn collect(&mut self, spec: &StateKeysConfig, path: &Utf8Path, text: &str) -> bool {
        let lang = match path.extension() {
            Some("py") => SupportLang::Python,
            Some("js") => SupportLang::JavaScript,
            _ => return false,
        };
        let tree = lang.ast_grep(text);
        let index = LineIndex::new(text);
        for node in tree.root().dfs() {
            if node.is_error() || node.is_missing() {
                return false;
            }
            if !matches!(node.kind().as_ref(), "call" | "call_expression") {
                continue;
            }
            let Some(function) = node.field("function") else {
                continue;
            };
            let writer = spec.writers.iter().any(|w| matches_api(&function, w));
            let reader = spec.readers.iter().any(|r| matches_api(&function, r));
            if !writer && !reader {
                continue;
            }
            let arg = node.field("arguments").and_then(|args| {
                args.children()
                    .find(|c| c.is_named() && c.kind() != "comment")
            });
            let Some(arg) = arg.filter(|a| a.kind() == "string" && literal(&a.text())) else {
                if writer {
                    return false;
                }
                continue;
            };
            let span = Span::new(arg.range().start + 1, arg.range().end - 1);
            let key = &text[span.start..span.end];
            if !(8..=64).contains(&key.len())
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_:-. ".contains(&b))
            {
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
                self.writes.entry(key.to_owned()).or_insert(location);
            }
        }
        true
    }

    fn report(self, name: &str, spec: &StateKeysConfig, out: &mut Vec<Diagnostic>) {
        let mut candidates = BTreeMap::<&str, BTreeSet<&str>>::new();
        for read in self.reads.keys() {
            variants(read, |variant| {
                if let Some((write, _)) = self.writes.get_key_value(variant) {
                    candidates.entry(read).or_default().insert(write);
                }
            });
        }
        // Probe both directions to find missing as well as extra letters.
        for write in self.writes.keys() {
            variants(write, |variant| {
                if let Some((read, _)) = self.reads.get_key_value(variant) {
                    candidates.entry(read).or_default().insert(write);
                }
            });
        }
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
                out.push(
                    Diagnostic::new(
                        ID,
                        NAME,
                        Severity::Warning,
                        format!(
                            "No declared writer for `{read}` in `{name}`. Did you mean `{write}`?"
                        ),
                        location.clone(),
                    )
                    .with_confidence(Confidence::Medium)
                    .with_related(self.writes[*write].clone(), "Similar key written here"),
                );
            }
        }
    }
}

fn literal(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2
        && matches!(bytes[0], b'\'' | b'"')
        && bytes.first() == bytes.last()
        && !text[1..text.len() - 1].contains(['\\', '\'', '"'])
}

// Bound work per key; do not conflate numbered variants or word boundaries.
fn variants(key: &str, mut visit: impl FnMut(&str)) {
    debug_assert!(key.is_ascii() && key.len() >= 8);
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

#[cfg(test)]
mod tests {
    use super::*;
    use lintpile_core::{FileMetadata, MemoryReadOnlyFs};
    use std::sync::Arc;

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
        let metadata = FileMetadata {
            size: source.len() as u64,
            ..Default::default()
        };
        let mut fs = MemoryReadOnlyFs::new();
        fs.insert(path, source.to_vec(), metadata.clone());
        let mut ctx = WorkspaceContext {
            root: ".".into(),
            fs: Arc::new(fs),
            files: vec![WorkspaceFileSummary {
                abs_path: path.into(),
                rel_path: path.into(),
                size: source.len(),
                metadata,
                is_binary: false,
            }],
        };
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
