use std::collections::BTreeMap;
use std::sync::Arc;

use camino::Utf8PathBuf;
use serde::{Deserialize, Serialize};

use crate::{
    Confidence, Diagnostic, FileMetadata, LineCol, LineIndex, LintpileConfig, MemoryReadOnlyFs,
    ReadOnlyFs, RuleCategory, Severity, Span,
};

/// Static metadata describing a rule exposed by any linter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleMetadata {
    pub id: String,
    pub linter: String,
    pub name: String,
    pub description: String,
    pub default_severity: Severity,
    #[serde(default)]
    pub category: RuleCategory,
    #[serde(default)]
    pub confidence: Confidence,
    pub fixable: bool,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requires: BTreeMap<String, String>,
    pub docs_url: Option<String>,
}

/// Read-only view of a single file passed to linters.
/// Rules never perform direct filesystem I/O; file metadata is pre-populated here.
#[derive(Debug, Clone)]
pub struct FileContext {
    pub abs_path: Utf8PathBuf,
    pub rel_path: Utf8PathBuf,
    pub bytes: Vec<u8>,
    pub metadata: FileMetadata,
    pub is_binary: bool,
    pub text: Option<String>,
    pub line_index: Option<LineIndex>,
}

impl FileContext {
    pub fn from_bytes(abs_path: Utf8PathBuf, rel_path: Utf8PathBuf, bytes: Vec<u8>) -> Self {
        let metadata = FileMetadata {
            size: bytes.len() as u64,
            ..FileMetadata::default()
        };
        Self::from_bytes_with_meta(abs_path, rel_path, bytes, metadata)
    }

    pub fn from_bytes_with_meta(
        abs_path: Utf8PathBuf,
        rel_path: Utf8PathBuf,
        bytes: Vec<u8>,
        metadata: FileMetadata,
    ) -> Self {
        let inspected = content_inspector::inspect(&bytes);
        let is_binary = inspected.is_binary();
        let (text, line_index) = if is_binary {
            (None, None)
        } else {
            match String::from_utf8(bytes.clone()) {
                Ok(s) => {
                    let idx = LineIndex::new(&s);
                    (Some(s), Some(idx))
                }
                Err(_) => (None, None),
            }
        };

        Self {
            abs_path,
            rel_path,
            bytes,
            metadata,
            is_binary,
            text,
            line_index,
        }
    }

    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    pub fn line_col(&self, offset: usize) -> Option<LineCol> {
        let text = self.text.as_deref()?;
        let idx = self.line_index.as_ref()?;
        Some(idx.line_col(text, offset))
    }

    pub fn snippet(&self, span: Span) -> Option<&str> {
        let text = self.text.as_deref()?;
        text.get(span.start..span.end)
    }

    pub fn extension(&self) -> Option<&str> {
        self.rel_path.extension()
    }
}

/// Lightweight metadata for workspace-wide checks (case collisions, symlinks, dependency graphs).
#[derive(Debug, Clone)]
pub struct WorkspaceFileSummary {
    pub abs_path: Utf8PathBuf,
    pub rel_path: Utf8PathBuf,
    pub is_binary: bool,
    pub size: usize,
    pub metadata: FileMetadata,
}

pub struct WorkspaceContext {
    pub root: Utf8PathBuf,
    pub files: Vec<WorkspaceFileSummary>,
    pub fs: Arc<dyn ReadOnlyFs>,
}

impl WorkspaceContext {
    pub fn with_memory_fs(root: Utf8PathBuf, files: Vec<WorkspaceFileSummary>) -> Self {
        Self {
            root,
            files,
            fs: Arc::new(MemoryReadOnlyFs::new()),
        }
    }
}

/// Optional authoring evidence for a declarative rule. Origins are in load order.
#[derive(Default)]
pub struct RuleAudit {
    pub id: String,
    pub origins: Vec<String>,
    pub changed_override: bool,
    pub eligible: std::collections::BTreeSet<Utf8PathBuf>,
    /// For each deletion that changed diagnostics, lines losing the last hit for this ID.
    /// An empty map means only diagnostic details or multiplicity changed.
    pub branch_losses: BTreeMap<usize, BTreeMap<Utf8PathBuf, Vec<usize>>>,
    pub warnings: Vec<(&'static str, String)>,
}

/// A staged rule that needs versioned text conversion and binary prefix evidence.
pub struct GitTextRule {
    pub extensions: &'static [&'static str],
    pub check: fn(&GitTextFile) -> Option<Diagnostic>,
}

/// Prefix of a staged blob subject to forced Git text conversion.
pub struct GitTextFile {
    pub path: Utf8PathBuf,
    pub prefix: Vec<u8>,
    pub export_crlf: bool,
}

/// Core trait implemented by every native Rust linter and declarative rule engine.
pub trait Linter: Send + Sync {
    fn audit_rules(&self, _fixtures: &[(FileContext, LintpileConfig)]) -> Vec<RuleAudit> {
        Vec::new()
    }

    /// Whether skipping the text of this selected path leaves source checks incomplete.
    fn expects_source(&self, _path: &camino::Utf8Path, _config: &LintpileConfig) -> bool {
        false
    }

    fn name(&self) -> &str;
    fn rules(&self) -> Vec<RuleMetadata>;

    /// Return an index (even if empty) when a parser recognizes this source language.
    fn suppressions(
        &self,
        _ctx: &FileContext,
        _config: &LintpileConfig,
    ) -> Option<crate::SuppressionIndex> {
        None
    }

    /// The staged regular file has exactly the former Git symlink's target bytes.
    fn check_replaced_symlink(
        &self,
        _path: &camino::Utf8Path,
        _config: &LintpileConfig,
    ) -> Option<Diagnostic> {
        None
    }

    /// Opt in to versioned text-conversion evidence for selected asset types.
    fn git_text_rule(&self, _config: &LintpileConfig) -> Option<GitTextRule> {
        None
    }

    /// Manifests needed to build the dependency graph even in a scoped run.
    fn is_workspace_manifest(&self, _path: &camino::Utf8Path) -> bool {
        false
    }

    /// Additional analysis inputs that are absent from the workspace configuration.
    fn cache_key(&self) -> &str {
        self.name()
    }

    /// Reject rewrites that introduce parse errors in a previously valid file.
    fn accepts_rewrite(
        &self,
        _before: &FileContext,
        _after: &str,
        _config: &LintpileConfig,
    ) -> bool {
        true
    }
    fn check_file(&self, ctx: &FileContext, config: &LintpileConfig) -> Vec<Diagnostic>;

    /// Optional reference execution for fixture tests, bypassing only search optimizations.
    fn check_file_unfiltered(
        &self,
        _ctx: &FileContext,
        _config: &LintpileConfig,
    ) -> Option<Vec<Diagnostic>> {
        None
    }

    fn check_workspace(
        &self,
        _ctx: &WorkspaceContext,
        _config: &LintpileConfig,
    ) -> Vec<Diagnostic> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_context_tracks_size_in_bytes() {
        let bytes = "café".as_bytes().to_vec();
        let ctx = FileContext::from_bytes("a".into(), "a".into(), bytes);
        assert_eq!(ctx.metadata.size, 5);
    }
}
