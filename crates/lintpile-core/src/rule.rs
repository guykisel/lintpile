use std::collections::BTreeMap;
use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use serde::{Deserialize, Serialize};

use crate::{
    Confidence, Diagnostic, FileMetadata, LineCol, LineIndex, LintpileConfig, Location,
    MemoryReadOnlyFs, ReadOnlyFs, RuleCategory, Severity, SourceSlice, Span,
};

/// Author-declared validation within the documented scope, not a policy level.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleMaturity {
    #[default]
    Unassessed,
    Experimental,
    Preview,
    Stable,
}

impl RuleMaturity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unassessed => "unassessed",
            Self::Experimental => "experimental",
            Self::Preview => "preview",
            Self::Stable => "stable",
        }
    }
}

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
    #[serde(default)]
    pub maturity: RuleMaturity,
    pub fixable: bool,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub requires: BTreeMap<String, String>,
    pub docs_url: Option<String>,
}

/// Final registration conflict, after each pack has resolved its own overlays.
#[derive(Debug)]
pub struct DuplicateRule {
    pub id: String,
    owners: String,
}

impl std::fmt::Display for DuplicateRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "duplicate rule ID {:?} registered by {}; give each rule a unique ID",
            self.id, self.owners
        )
    }
}

impl std::error::Error for DuplicateRule {}

/// One configured assembly, after pack-local overlays and before policy selection.
/// Keep the owners immutable so their registrations cannot drift between consumers.
pub struct RegisteredPacks {
    packs: Vec<Box<dyn Linter>>,
    catalog: BTreeMap<String, RuleRegistration>,
}

impl RegisteredPacks {
    pub fn new(packs: Vec<Box<dyn Linter>>) -> Result<Self, DuplicateRule> {
        let catalog = rule_registrations(&packs)?;
        Ok(Self { packs, catalog })
    }

    pub fn linters(&self) -> &[Box<dyn Linter>] {
        &self.packs
    }

    pub fn catalog(&self) -> &BTreeMap<String, RuleRegistration> {
        &self.catalog
    }

    pub fn missing_overrides<'a>(&self, cfg: &'a LintpileConfig) -> Vec<&'a String> {
        cfg.rules
            .keys()
            .filter(|id| !self.catalog.contains_key(*id))
            .collect()
    }

    pub fn into_parts(self) -> (Vec<Box<dyn Linter>>, BTreeMap<String, RuleRegistration>) {
        (self.packs, self.catalog)
    }
}

/// Policy and fixtures address a rule by ID alone, even within a single pack.
pub fn rule_registry(
    linters: &[Box<dyn Linter>],
) -> Result<BTreeMap<String, RuleMetadata>, DuplicateRule> {
    collect_rules(linters, |_, rule| rule)
}

/// Execution constraints belong to the registering pack, not its display name.
pub struct RuleRegistration {
    pub metadata: RuleMetadata,
    pub workspace_only: bool,
}

/// Validate the same IDs as `rule_registry`, retaining the scope declared by each owner.
pub fn rule_registrations(
    linters: &[Box<dyn Linter>],
) -> Result<BTreeMap<String, RuleRegistration>, DuplicateRule> {
    collect_rules(linters, |pack, metadata| RuleRegistration {
        workspace_only: pack.workspace_only(&metadata.id),
        metadata,
    })
}

impl std::borrow::Borrow<RuleMetadata> for RuleRegistration {
    fn borrow(&self) -> &RuleMetadata {
        &self.metadata
    }
}

// Build just the requested view and check conflicts before losing pack identity.
fn collect_rules<T: std::borrow::Borrow<RuleMetadata>>(
    linters: &[Box<dyn Linter>],
    register: impl Fn(&dyn Linter, RuleMetadata) -> T,
) -> Result<BTreeMap<String, T>, DuplicateRule> {
    use std::collections::btree_map::Entry;

    let mut registry = BTreeMap::<String, T>::new();
    for pack in linters {
        for rule in pack.rules() {
            match registry.entry(rule.id.clone()) {
                Entry::Vacant(slot) => {
                    slot.insert(register(pack.as_ref(), rule));
                }
                Entry::Occupied(slot) => {
                    let previous = slot.get().borrow();
                    return Err(DuplicateRule {
                        id: rule.id,
                        owners: format!(
                            "{} ({:?}) and {} ({:?})",
                            previous.linter, previous.name, rule.linter, rule.name
                        ),
                    });
                }
            }
        }
    }
    Ok(registry)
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
    pub(crate) probe: Option<Box<crate::observation::Probe>>,
    pub(crate) syntax: crate::syntax::Slot,
}

impl FileContext {
    pub fn from_bytes(abs_path: Utf8PathBuf, rel_path: Utf8PathBuf, bytes: Vec<u8>) -> Self {
        let metadata = FileMetadata {
            size: bytes.len() as u64,
            ..FileMetadata::default()
        };
        Self::from_bytes_with_meta(abs_path, rel_path, bytes, metadata)
    }

    /// Apply the same content sniffing to selected files and graph companions.
    pub fn is_binary_content(bytes: &[u8]) -> bool {
        content_inspector::inspect(bytes).is_binary()
    }

    pub fn from_bytes_with_meta(
        abs_path: Utf8PathBuf,
        rel_path: Utf8PathBuf,
        bytes: Vec<u8>,
        metadata: FileMetadata,
    ) -> Self {
        let is_binary = Self::is_binary_content(&bytes);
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
            probe: None,
            syntax: crate::syntax::Slot::default(),
        }
    }

    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// Borrow the complete text with file-relative spans, if available.
    pub fn source(&self) -> Option<SourceSlice<'_>> {
        self.text().map(SourceSlice::new)
    }

    pub fn line_col(&self, offset: usize) -> Option<LineCol> {
        let text = self.text.as_deref()?;
        let idx = self.line_index.as_ref()?;
        Some(idx.line_col(text, offset))
    }

    /// Build a primary or related location for a byte span in this file.
    /// The span is preserved as supplied. Without indexed text, the relative
    /// path and span are still available but line and column are absent.
    pub fn location(&self, span: Span) -> Location {
        Location::file(self.rel_path.clone()).with_span(span, self.line_col(span.start))
    }

    pub fn snippet(&self, span: Span) -> Option<&str> {
        let text = self.text.as_deref()?;
        text.get(span.start..span.end)
    }

    pub fn extension(&self) -> Option<&str> {
        self.rel_path.extension()
    }

    /// Classify the final extension only, not the contents or parent directories.
    pub fn is_markdown(&self) -> bool {
        self.extension()
            .is_some_and(crate::fs::is_markdown_extension)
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
    pub script_calls: crate::script::ScriptCalls,
    pub root: Utf8PathBuf,
    pub files: Vec<WorkspaceFileSummary>,
    pub fs: Arc<dyn ReadOnlyFs>,
}

/// Summary evidence from a single workspace, not a target membership list.
/// Missing and duplicate entries say nothing about authoritative removal.
pub struct SnapshotFiles<'a, K: ?Sized = Utf8Path> {
    workspace: &'a WorkspaceContext,
    config: &'a LintpileConfig,
    files: BTreeMap<&'a K, Result<&'a WorkspaceFileSummary, FileGap>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileGap {
    Missing,
    Duplicate,
    Symlink,
    Unreadable,
}

impl<'a, K: Ord + ?Sized> SnapshotFiles<'a, K> {
    /// Index selected relative paths without reading files. Return `None` to
    /// skip unrelated paths. Use `Some` for path equality or project to `str`
    /// for exact spelling. Keep every occurrence of each requested key.
    pub fn new(
        workspace: &'a WorkspaceContext,
        config: &'a LintpileConfig,
        key: impl Fn(&'a Utf8Path) -> Option<&'a K>,
    ) -> Self {
        let mut files = BTreeMap::new();
        for file in &workspace.files {
            if let Some(path) = key(&file.rel_path) {
                files
                    .entry(path)
                    .and_modify(|slot| *slot = Err(FileGap::Duplicate))
                    .or_insert_with(|| {
                        if file.metadata.is_symlink {
                            Err(FileGap::Symlink)
                        } else {
                            Ok(file)
                        }
                    });
            }
        }
        Self {
            workspace,
            config,
            files,
        }
    }

    /// Selected keys in order, including duplicates (once) and symlinks.
    /// A key's presence is not evidence of a usable file.
    pub fn keys(&self) -> impl Iterator<Item = &'a K> + '_ {
        self.files.keys().copied()
    }

    /// Was a summary supplied, even if the lookup is ambiguous or a link?
    pub fn contains_key(&self, path: &K) -> bool {
        self.files.contains_key(path)
    }

    /// Check all selected paths before reading any of them.
    pub fn has_duplicates(&self) -> bool {
        self.files
            .values()
            .any(|entry| matches!(entry, Err(FileGap::Duplicate)))
    }

    /// A unique non-link summary, not proof that the contents are readable.
    pub fn file(&self, path: &K) -> Result<&'a WorkspaceFileSummary, FileGap> {
        self.files
            .get(path)
            .copied()
            .unwrap_or(Err(FileGap::Missing))
    }

    /// Bounded complete text from the same snapshot. Does not cache bytes.
    pub fn text(&self, path: &K) -> Result<String, FileGap> {
        self.workspace
            .read_text(self.file(path)?, self.config)
            .ok_or(FileGap::Unreadable)
    }
}

impl WorkspaceContext {
    /// Index this linter's manifest summaries without reading their contents.
    pub fn manifest_files<'a>(
        &'a self,
        config: &'a LintpileConfig,
        linter: &dyn Linter,
    ) -> SnapshotFiles<'a> {
        SnapshotFiles::new(self, config, |path| {
            linter
                .needs_workspace_manifest(path, config)
                .then_some(path)
        })
    }

    /// Read a bounded source for classification or decoding. Request one
    /// extra byte so a growing input cannot be mistaken for a complete file.
    pub fn read_source_bytes(
        &self,
        file: &WorkspaceFileSummary,
        config: &LintpileConfig,
    ) -> anyhow::Result<Vec<u8>> {
        self.read_bounded_bytes(file, config.workspace.max_text_read_bytes)
    }

    /// Read the exact size of a regular input under a caller-specified byte cap.
    /// Like `read_source_bytes`, this cannot detect same-size substitutions.
    pub fn read_bounded_bytes(
        &self,
        file: &WorkspaceFileSummary,
        max_bytes: u64,
    ) -> anyhow::Result<Vec<u8>> {
        use anyhow::{ensure, Context};
        ensure!(
            !file.metadata.is_symlink
                && file.metadata.size <= max_bytes
                && file.metadata.size == file.size as u64,
            "unavailable graph input: {}",
            file.rel_path
        );
        let limit = file.size.checked_add(1).context("graph input too large")?;
        let bytes = self.fs.read_prefix(&file.rel_path, limit)?;
        ensure!(
            bytes.len() == file.size,
            "graph input changed size: {}",
            file.rel_path
        );
        Ok(bytes)
    }

    /// Read a complete UTF-8 graph input, never a truncated prefix.
    pub fn read_text(
        &self,
        file: &WorkspaceFileSummary,
        config: &LintpileConfig,
    ) -> Option<String> {
        if file.is_binary || self.fs.graph_text_unavailable(&file.rel_path) {
            return None;
        }
        let bytes = self.read_source_bytes(file, config).ok()?;
        if bytes.contains(&0) {
            return None;
        }
        String::from_utf8(bytes).ok()
    }

    pub fn with_memory_fs(root: Utf8PathBuf, files: Vec<WorkspaceFileSummary>) -> Self {
        Self {
            root,
            files,
            script_calls: crate::script::ScriptCalls::default(),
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
    /// Fixtures whose primary span multiset changed, even if no line went quiet.
    pub branch_span_changes: BTreeMap<usize, std::collections::BTreeSet<Utf8PathBuf>>,
    pub warnings: Vec<(&'static str, String)>,
}

/// Independent consumers of one versioned Git attribute evaluation.
#[derive(Default)]
pub struct GitAttributeRules {
    pub text: Option<GitTextRule>,
    pub filter: Option<GitFilterRule>,
}

/// Compare a named driver with small staged blobs, regardless of extension.
pub struct GitFilterRule {
    pub driver: &'static str,
    pub check: fn(&GitFilterFile) -> Option<Diagnostic>,
}

pub struct GitFilterFile {
    pub path: Utf8PathBuf,
    pub matches_driver: bool,
    pub blob: GitFilterBlob,
}

/// Never interpret the leading bytes of a large file as a complete pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitFilterBlob {
    Complete(Vec<u8>),
    AtLeastOneKiB,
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

/// An opt-in authoring probe, never part of ordinary source checks.
pub enum ExclusionProbe {
    /// Recompiled effective rule after deleting one predicate.
    Variant {
        predicate: String,
        linter: Box<dyn Linter>,
    },
    Invalid(String),
    Budget(usize),
}

/// Minimum input for a selected file or required graph companion. Metadata checks can always run;
/// opportunistic checks need not require the content of unrelated assets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileInput {
    Metadata,
    Bytes,
    Text,
}

/// Findings remain useful even when the inventory cannot support a clean result.
#[derive(Debug, Default)]
#[must_use]
pub struct WorkspaceAnalysis {
    pub diagnostics: Vec<Diagnostic>,
    pub inventory: Inventory,
    /// Bounded examples for consumers that declare a required observation.
    pub input_gaps: crate::InputGaps,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Inventory {
    #[default]
    Complete,
    Partial,
}

/// One workspace analysis per engine run. Observe selected regular files in
/// parallel, including file-cache hits. Keep derived facts, not input buffers.
/// Links, over-limit files and unselected companions are not observed.
pub trait WorkspacePass: Sync {
    /// Optional scan-local reuse for Unreal package headers. Called before observation.
    fn attach_package_imports(&mut self, _imports: crate::package::PackageImports) {}

    fn observe(&self, path: &camino::Utf8Path, bytes: &[u8]);
    fn finish(self: Box<Self>, ctx: &WorkspaceContext) -> WorkspaceAnalysis;
}

/// Bytes to materialize for an unchanged graph companion. Selected files
/// always remain complete. The largest request wins across active graphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GraphInput {
    /// Only use bounded prefix reads; snapshot metadata may describe a prefix.
    Prefix(usize),
    /// Complete context for an active graph, not a trigger on its own.
    Companion,
    Complete,
}

impl GraphInput {
    pub fn activates(self) -> bool {
        match self {
            Self::Companion => false,
            Self::Prefix(_) | Self::Complete => true,
        }
    }
}

/// Core trait implemented by every native Rust linter and declarative rule engine.
pub trait Linter: Send + Sync {
    /// Whether an inline fixture candidate is actually a rule definition.
    /// Inspect the supplied bytes only; do not load or execute the rule.
    fn is_rule_definition(&self, _path: &camino::Utf8Path, _text: &str) -> bool {
        false
    }

    fn audit_rules(&self, _fixtures: &[(FileContext, LintpileConfig)]) -> Vec<RuleAudit> {
        Vec::new()
    }

    /// Bounded, independent deletions for one eligible rule ID.
    fn exclusion_probes(&self, _id: &str) -> Vec<ExclusionProbe> {
        Vec::new()
    }

    /// Could an enabled check for this path need the given target version?
    /// Asked only for unresolved target evidence, including on cache hits.
    fn needs_target(
        &self,
        _path: &camino::Utf8Path,
        _text: &str,
        _target: &str,
        _config: &LintpileConfig,
    ) -> bool {
        false
    }

    /// Does an enabled workspace check need this unresolved target?
    /// The context includes this pack's graph companions. Use existing
    /// inventory evidence, without reading files again.
    fn needs_workspace_target(
        &self,
        _ctx: &WorkspaceContext,
        _target: &str,
        _config: &LintpileConfig,
    ) -> bool {
        false
    }

    /// Text-only shorthand used by the default implementation of `file_input`.
    fn expects_source(&self, _path: &camino::Utf8Path, _config: &LintpileConfig) -> bool {
        false
    }

    /// Override for checks that need bytes even when decoding is not required.
    /// The same requirement applies to companions selected by this pack.
    fn file_input(&self, path: &camino::Utf8Path, config: &LintpileConfig) -> FileInput {
        if self.expects_source(path, config) {
            FileInput::Text
        } else {
            FileInput::Metadata
        }
    }

    fn name(&self) -> &str;
    fn rules(&self) -> Vec<RuleMetadata>;

    /// True only when this registered ID requires workspace analysis and
    /// cannot fire in `check_file`. False does not guarantee applicability.
    fn workspace_only(&self, _rule_id: &str) -> bool {
        false
    }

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

    /// Preserve existing text consumers when no driver comparison is requested.
    fn git_attribute_rules(&self, config: &LintpileConfig) -> GitAttributeRules {
        GitAttributeRules {
            text: self.git_text_rule(config),
            filter: None,
        }
    }

    /// Manifests needed to build the dependency graph even in a scoped run.
    fn is_workspace_manifest(&self, _path: &camino::Utf8Path) -> bool {
        false
    }

    /// Configuration-aware graph selection. Metadata-only graphs need not
    /// opt into source coverage to request companions.
    fn needs_workspace_manifest(&self, path: &camino::Utf8Path, _config: &LintpileConfig) -> bool {
        self.is_workspace_manifest(path)
    }

    /// Graph selection and snapshot requirements. Prefix consumers account
    /// for unavailable evidence themselves, independently of text coverage.
    fn graph_input(&self, path: &camino::Utf8Path, config: &LintpileConfig) -> Option<GraphInput> {
        self.needs_workspace_manifest(path, config)
            .then_some(GraphInput::Complete)
    }

    /// Disk policy files loaded by this pack, including overridden definitions.
    /// Hosts can protect their working counterparts from auxiliary writes.
    /// Use paths relative to the project being loaded, not a temporary snapshot
    /// prefix. Absolute paths designate external policy. Omit embedded rules.
    fn policy_files(&self) -> &[std::path::PathBuf] {
        &[]
    }

    /// Active rule IDs that deliberately skip this selected path under a
    /// pack-local limit. Baseline reductions require the same exclusions on
    /// both sides. Use stable order and only the supplied summary (also on
    /// cache hits). Missing required inputs still need partial coverage.
    fn baseline_exclusions(
        &self,
        _file: &WorkspaceFileSummary,
        _config: &LintpileConfig,
    ) -> &'static [&'static str] {
        &[]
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

    /// Override location filtering for VCS changes when a finding depends on
    /// absent evidence. Return only results affected by the selected inputs.
    /// None keeps the usual primary/related path filter.
    fn check_workspace_changes(
        &self,
        _ctx: &WorkspaceContext,
        _config: &LintpileConfig,
        _selected: &std::collections::BTreeSet<&camino::Utf8Path>,
    ) -> Option<Vec<Diagnostic>> {
        None
    }

    /// For packs that provide their own change projection, carry its coverage too.
    /// Returning None uses the ordinary workspace analysis and engine projection.
    fn analyze_workspace_changes(
        &self,
        ctx: &WorkspaceContext,
        config: &LintpileConfig,
        selected: &std::collections::BTreeSet<&camino::Utf8Path>,
    ) -> Option<WorkspaceAnalysis> {
        self.check_workspace_changes(ctx, config, selected)
            .map(|diagnostics| WorkspaceAnalysis {
                diagnostics,
                ..WorkspaceAnalysis::default()
            })
    }

    /// Optional replacement for `analyze_workspace` that can reuse file reads.
    /// A custom `analyze_workspace_changes` result still takes precedence.
    fn workspace_pass<'a>(
        &'a self,
        _config: &'a LintpileConfig,
    ) -> Option<Box<dyn WorkspacePass + 'a>> {
        None
    }

    /// The engine projects diagnostics onto the selected paths, not coverage.
    /// Packs with fallible inventories should return their status here.
    fn analyze_workspace(
        &self,
        ctx: &WorkspaceContext,
        config: &LintpileConfig,
    ) -> WorkspaceAnalysis {
        WorkspaceAnalysis {
            diagnostics: self.check_workspace(ctx, config),
            ..WorkspaceAnalysis::default()
        }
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
    fn markdown_uses_the_final_file_extension() {
        for (path, expected) in [
            ("guide.MD", true),
            ("dir/guide.en.Markdown", true),
            ("guide.md.bak", false),
            ("guide.mdx", false),
            (".md", false),
            ("docs.md/README", false),
        ] {
            let ctx = FileContext::from_bytes(path.into(), path.into(), Vec::new());
            assert_eq!(ctx.is_markdown(), expected, "{path}");
        }
    }

    #[test]
    fn missing_maturity_is_not_evidence_of_stability() {
        let rule = RuleMetadata::new("test", "test/demo", "Demo", "Example", Severity::Warning);
        let mut json = serde_json::to_value(rule).unwrap();
        assert_eq!(json["maturity"], "unassessed");
        json.as_object_mut().unwrap().remove("maturity");
        let legacy: RuleMetadata = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(legacy.maturity, RuleMaturity::Unassessed);
        json["maturity"] = "previeww".into();
        assert!(serde_json::from_value::<RuleMetadata>(json).is_err());
    }

    #[test]
    fn location_uses_relative_path_and_start_column_in_characters() {
        let file = FileContext::from_bytes(
            "/project/src/a.py".into(),
            "src/a.py".into(),
            "a\r\néfoo".as_bytes().to_vec(),
        );
        let span = Span::new(5, 8);
        assert_eq!(file.snippet(span), Some("foo"));
        let hit = file
            .source()
            .unwrap()
            .lines()
            .find_map(|line| line.find("foo"))
            .unwrap();
        assert_eq!(hit.span(), span);
        assert_eq!(
            file.location(span),
            Location {
                path: "src/a.py".into(),
                span: Some(span),
                line_col: Some(LineCol { line: 2, column: 2 }),
            }
        );
    }

    #[test]
    fn location_keeps_binary_offsets_without_inventing_coordinates() {
        let file = FileContext::from_bytes("/project/a.bin".into(), "a.bin".into(), vec![0, 255]);
        assert!(file.source().is_none());
        let span = Span::new(1, 2);
        assert_eq!(
            file.location(span),
            Location {
                path: "a.bin".into(),
                span: Some(span),
                line_col: None,
            }
        );
    }

    #[test]
    fn snapshot_keys_preserve_the_callers_path_equivalence() {
        let summary = |path: &str| WorkspaceFileSummary {
            abs_path: path.into(),
            rel_path: path.into(),
            size: 0,
            metadata: FileMetadata::default(),
            is_binary: false,
        };
        let mut link = summary("link");
        link.metadata.is_symlink = true;
        let config = LintpileConfig::default();
        let mut ws = WorkspaceContext::with_memory_fs(
            ".".into(),
            vec![summary("a/b"), summary("a/./b"), link],
        );
        for _ in 0..2 {
            let paths = SnapshotFiles::new(&ws, &config, Some);
            assert!(paths.has_duplicates());
            assert_eq!(
                paths.keys().collect::<Vec<_>>(),
                [Utf8Path::new("a/b"), Utf8Path::new("link")]
            );
            assert!(paths.contains_key(Utf8Path::new("a/b")));
            assert!(!paths.contains_key(Utf8Path::new("absent")));
            assert_eq!(paths.text(Utf8Path::new("a/b")), Err(FileGap::Duplicate));
            let exact = SnapshotFiles::new(&ws, &config, |p| Some(p.as_str()));
            assert!(!exact.has_duplicates());
            assert_eq!(exact.text("link"), Err(FileGap::Symlink));
            assert!(exact.file("a/b").is_ok());
            assert_eq!(exact.text("a/b"), Err(FileGap::Unreadable));
            assert_eq!(exact.text("a//b"), Err(FileGap::Missing));
            ws.files.reverse();
        }
    }

    #[test]
    fn workspace_text_checks_size_before_reading_and_rejects_partial_input() {
        use anyhow::Result;
        use camino::Utf8Path;
        use std::sync::Mutex;

        struct Probe {
            text: &'static str,
            limits: Mutex<Vec<usize>>,
        }
        impl ReadOnlyFs for Probe {
            fn exists(&self, _: &Utf8Path) -> bool {
                unreachable!()
            }
            fn metadata(&self, _: &Utf8Path) -> Result<FileMetadata> {
                unreachable!()
            }
            fn read_dir(&self, _: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
                unreachable!()
            }
            fn read_bytes(&self, _: &Utf8Path) -> Result<Vec<u8>> {
                panic!("unbounded read")
            }
            fn read_prefix(&self, _: &Utf8Path, limit: usize) -> Result<Vec<u8>> {
                self.limits.lock().unwrap().push(limit);
                Ok(self.text.bytes().take(limit).collect())
            }
        }
        let snapshot = |text| {
            let probe = Arc::new(Probe {
                text,
                limits: Mutex::default(),
            });
            let ctx = WorkspaceContext {
                script_calls: crate::script::ScriptCalls::default(),
                root: ".".into(),
                files: vec![],
                fs: probe.clone(),
            };
            (ctx, probe)
        };
        let (ctx, probe) = snapshot("{} ");
        let mut cfg = LintpileConfig::default();
        cfg.workspace.max_text_read_bytes = 4;
        let mut file = WorkspaceFileSummary {
            abs_path: "A.asmdef".into(),
            rel_path: "A.asmdef".into(),
            size: 3,
            metadata: FileMetadata {
                size: 3,
                ..Default::default()
            },
            is_binary: false,
        };
        // Even a syntactically complete JSON prefix must not count as the file.
        for size in [5, 2, 4] {
            file.size = size;
            file.metadata.size = size as u64;
            assert_eq!(ctx.read_text(&file, &cfg), None);
        }
        file.size = 3;
        assert_eq!(ctx.read_text(&file, &cfg), None);
        file.metadata.size = 3;
        cfg.workspace.max_text_read_bytes = 3;
        file.is_binary = true;
        assert_eq!(ctx.read_text(&file, &cfg), None);
        file.is_binary = false;
        file.metadata.is_symlink = true;
        assert_eq!(ctx.read_text(&file, &cfg), None);
        file.metadata.is_symlink = false;
        assert_eq!(ctx.read_text(&file, &cfg).as_deref(), Some("{} "));
        assert_eq!(*probe.limits.lock().unwrap(), [3, 5, 4]);

        // Identical path and summary, different snapshots. Limits count bytes, not characters.
        for text in ["é!", "à!"] {
            let (mut other, source) = snapshot(text);
            other.files.push(file.clone());
            let index = SnapshotFiles::new(&other, &cfg, Some);
            assert!(index.file(&file.rel_path).is_ok());
            assert_eq!(index.text(Utf8Path::new("missing")), Err(FileGap::Missing));
            assert!(source.limits.lock().unwrap().is_empty());
            assert_eq!(index.text(&file.rel_path).as_deref(), Ok(text));
            assert_eq!(*source.limits.lock().unwrap(), [4]);
        }

        // Even with no configured cap, the extra byte must fit before any I/O.
        let mut huge = file.clone();
        huge.size = usize::MAX;
        huge.metadata.size = usize::MAX as u64;
        cfg.workspace.max_text_read_bytes = u64::MAX;
        assert_eq!(ctx.read_text(&huge, &cfg), None);
        assert_eq!(*probe.limits.lock().unwrap(), [3, 5, 4]);

        let mut mem = MemoryReadOnlyFs::new();
        for (path, data) in [("nul", b"{}\0"), ("invalid", b"{}\xff")] {
            mem.insert(path, data.to_vec(), file.metadata.clone());
        }
        let ctx = WorkspaceContext {
            fs: Arc::new(mem),
            ..ctx
        };
        for path in ["nul", "invalid", "missing"] {
            file.rel_path = path.into();
            assert_eq!(ctx.read_text(&file, &cfg), None);
        }
    }

    #[test]
    fn memory_context_tracks_size_in_bytes() {
        let bytes = "café".as_bytes().to_vec();
        let ctx = FileContext::from_bytes("a".into(), "a".into(), bytes);
        assert_eq!(ctx.metadata.size, 5);
    }
}
