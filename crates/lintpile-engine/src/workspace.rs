//! Expand graph dependencies without changing the selected paths for file checks.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

use anyhow::Result;
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::file_id::ByteRoles;
use lintpile_core::{
    Diagnostic, FileContext, FileInput, FileMetadata, Inventory, Linter, LintpileConfig,
    PathFilter, ReadOnlyFs, WorkspaceAnalysis, WorkspaceContext, WorkspaceFileSummary,
    WorkspacePass,
};
use tracing::info_span;

use crate::{cache::TextState, discover_targets, SelectedInputs, SourceInput};

#[derive(Clone, Copy)]
pub(super) enum GraphScope<'a> {
    Paths,
    Changes(&'a [Utf8PathBuf]),
    Snapshot(&'a lintpile_vcs::Snapshot),
}

#[derive(Default)]
pub(super) struct WorkspaceEvidence {
    roles: ByteRoles,
    // Absolute paths, including metadata-only companions with no byte observation.
    sources: BTreeMap<Utf8PathBuf, Option<Companion>>,
    ignore_candidates: BTreeSet<Utf8PathBuf>,
    partial_inventories: usize,
    input_gaps: lintpile_core::InputGaps,
}

struct Companion {
    observed: SourceInput,
    missing: bool,
}

// The ignore walker can run without Git. Mirror the bounded config
// candidates in ignore::gitignore::gitconfig_excludes_path, including
// fallbacks if a higher-priority file does not specify an excludes file.
fn walk_policy() -> Result<Vec<Utf8PathBuf>> {
    use std::{env, path::PathBuf};

    let home = env::home_dir();
    let xdg = env::var_os("XDG_CONFIG_HOME")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|dir| dir.join(".config")));
    let system = env::var_os("GIT_CONFIG_SYSTEM")
        .filter(|path| !path.is_empty())
        .map_or_else(|| PathBuf::from("/etc/gitconfig"), PathBuf::from);
    [
        ignore::gitignore::gitconfig_excludes_path(),
        env::var_os("GIT_CONFIG_GLOBAL").map(PathBuf::from),
        home.map(|dir| dir.join(".gitconfig")),
        xdg.map(|dir| dir.join("git/config")),
        Some(system),
    ]
    .into_iter()
    .flatten()
    .filter(|path| path.is_file())
    .map(|path| Ok(Utf8PathBuf::try_from(std::path::absolute(path)?)?))
    .collect()
}

// The index must be materialized before file proposals are known.
// One extra byte distinguishes a complete model from a cut prefix.
pub(super) fn edit_context(
    config: &LintpileConfig,
) -> impl Fn(&Utf8Path) -> Option<lintpile_core::GraphInput> {
    let cap = usize::try_from(config.workspace.max_text_read_bytes)
        .unwrap_or(usize::MAX)
        .saturating_add(1);
    move |path| ByteRoles::is_model(path).then_some(lintpile_core::GraphInput::Prefix(cap))
}

impl WorkspaceEvidence {
    pub(super) fn protect(
        &self,
        diagnostics: &mut [Diagnostic],
        fix_candidates: &mut Vec<super::FixCandidate>,
    ) {
        // Cross-file evidence never enters the file cache. Block both the
        // report and the batch that would regenerate those edits from scratch.
        for diagnostic in diagnostics {
            if diagnostic.fix.is_some()
                && self
                    .roles
                    .requires_byte_preservation(&diagnostic.location.path)
            {
                diagnostic.fix_withheld = Some(lintpile_core::FixWithheld::ByteSensitive);
            }
        }
        fix_candidates.retain(|(_, path, _, _)| !self.roles.requires_byte_preservation(path));
    }

    // Ignore files may hide themselves, or every source below this directory.
    // Record their locations before selection, not from surviving file names.
    pub(super) fn walked(&mut self, dir: &Utf8Path) {
        self.ignore_candidates.insert(dir.join(".ignore"));
        self.ignore_candidates.insert(dir.join(".gitignore"));
        let marker = dir.join(".git");
        if marker.is_file() {
            self.ignore_candidates.insert(marker.clone());
            if let Some(common) = crate::scope::linked_common_dir(&marker) {
                self.ignore_candidates.insert(common.join("info/exclude"));
            }
        } else {
            self.ignore_candidates.insert(marker.join("info/exclude"));
        }
    }

    pub(super) fn preflight(
        &self,
        files: &[(Utf8PathBuf, Utf8PathBuf)],
        snapshot: Option<&lintpile_vcs::Snapshot>,
        validate: impl FnOnce(SelectedInputs<'_>) -> Result<()>,
    ) -> Result<()> {
        if let Some(view) = snapshot {
            return validate(SelectedInputs::Staged(view));
        }
        // WalkBuilder uses this resolver, not necessarily Git's repository
        // configuration. Relative paths are opened from the host's cwd.
        let global = if self.ignore_candidates.is_empty() {
            Vec::new()
        } else {
            walk_policy()?
        };
        let mut paths = files
            .iter()
            .map(|(absolute, _)| absolute)
            .chain(self.sources.keys())
            .chain(global.iter())
            // Only probe candidates if the host consumes working inputs.
            .chain(self.ignore_candidates.iter().filter(|path| path.is_file()))
            .map(Utf8PathBuf::as_path);
        validate(SelectedInputs::Working(&mut paths))
    }

    pub(super) fn record(self, metrics: &mut lintpile_telemetry::RunMetrics) {
        metrics.input_gaps = self.input_gaps;
        let coverage = &mut metrics.source_coverage;
        for source in self.sources.into_values().flatten().filter(|s| s.missing) {
            source.observed.record(coverage);
        }
        coverage.partial_inventories = self.partial_inventories;
    }
}

/// Keep a pack's direct selection alive from proposed extraction through analysis.
pub(super) enum Pack<'a> {
    All(&'a dyn Linter),
    Scoped(Box<dyn Linter>),
}

impl Pack<'_> {
    pub(super) fn linter(&self) -> &dyn Linter {
        match self {
            Self::All(pack) => *pack,
            Self::Scoped(pack) => pack.as_ref(),
        }
    }
}

pub(super) fn working_packs<'a>(
    linters: &'a [Box<dyn Linter>],
    scope: Option<GraphScope<'_>>,
    files: &[(Utf8PathBuf, Utf8PathBuf)],
) -> Vec<Pack<'a>> {
    let Some(scope) = scope else {
        return linters
            .iter()
            .map(|pack| Pack::All(pack.as_ref()))
            .collect();
    };
    let selected = files
        .iter()
        .map(|(_, path)| path.as_path())
        .chain(scope.deleted().iter().map(Utf8PathBuf::as_path));
    select(linters, selected)
}

pub(super) fn select<'a, 'p>(
    linters: &'a [Box<dyn Linter>],
    paths: impl Iterator<Item = &'p Utf8Path>,
) -> Vec<Pack<'a>> {
    // Avoid a second selection index unless a pack needs it.
    let keys = std::cell::LazyCell::new(|| paths.collect::<BTreeSet<_>>());
    linters
        .iter()
        .map(|pack| {
            pack.scope_workspace(&|path| keys.contains(path))
                .map_or(Pack::All(pack.as_ref()), Pack::Scoped)
        })
        .collect()
}

struct Check<'a> {
    linter: &'a dyn Linter,
    pass: Option<Box<dyn WorkspacePass + 'a>>,
    expand: bool,
}

pub(super) struct Checks<'a> {
    roles: Mutex<ByteRoles>,
    packs: Vec<Check<'a>>,
    config: &'a LintpileConfig,
    targets: Vec<(&'a str, AtomicBool)>,
}

impl<'a> Checks<'a> {
    pub(super) fn new(
        linters: &'a [Pack<'_>],
        config: &'a LintpileConfig,
        unresolved: &'a BTreeSet<String>,
        packages: Option<&lintpile_core::package::PackageImports>,
    ) -> Self {
        let packs = linters
            .iter()
            .map(Pack::linter)
            .map(|linter| Check {
                linter,
                pass: linter.workspace_pass(config).map(|mut pass| {
                    if let Some(packages) = packages {
                        pass.attach_package_imports(packages.clone());
                    }
                    pass
                }),
                expand: false,
            })
            .collect();
        let targets = unresolved
            .iter()
            .map(|target| (target.as_str(), AtomicBool::new(false)))
            .collect();
        Self {
            roles: Mutex::default(),
            packs,
            config,
            targets,
        }
    }

    pub(super) fn observe(&self, path: &Utf8Path, bytes: &[u8]) {
        // Selected bytes, including cache hits. Do not reopen the model.
        if let Some(roles) = ByteRoles::from_file(path, bytes)
            && let Ok(mut collected) = self.roles.lock()
        {
            collected.merge(roles);
        }
        for pass in self.packs.iter().filter_map(|check| check.pass.as_ref()) {
            pass.observe(path, bytes);
        }
        // A diagnostic cache hit doesn't establish why a rule didn't run.
        // Check each failed target until one selected consumer needs it.
        self.observe_targets(|target| {
            !FileContext::is_binary_content(bytes)
                && std::str::from_utf8(bytes).is_ok_and(|text| {
                    self.packs
                        .iter()
                        .any(|c| c.linter.needs_target(path, text, target, self.config))
                })
        });
    }

    fn observe_targets(&self, needs: impl Fn(&str) -> bool) {
        for (target, needed) in &self.targets {
            if !needed.load(Ordering::Relaxed) && needs(target) {
                needed.store(true, Ordering::Relaxed);
            }
        }
    }

    pub(super) fn unresolved_targets(&self) -> Option<std::num::NonZeroUsize> {
        std::num::NonZeroUsize::new(
            self.targets
                .iter()
                .filter(|(_, needed)| needed.load(Ordering::Relaxed))
                .count(),
        )
    }

    pub(super) fn finish(
        mut self,
        ws_ctx: &WorkspaceContext,
        evidence: &mut WorkspaceEvidence,
        scope: Option<GraphScope<'_>>,
        linter_timings: &Mutex<BTreeMap<String, Duration>>,
        all_diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<Option<std::num::NonZeroUsize>> {
        let config = self.config;
        let _ws_span = info_span!("lintpile::workspace").entered();
        let mut packs = std::mem::take(&mut self.packs);
        let edits = all_diagnostics.iter().any(|diag| diag.fix.is_some());
        evidence.roles = std::mem::take(
            self.roles
                .get_mut()
                .map_err(|_| anyhow::anyhow!("asset role collection failed"))?,
        );
        let companions = match scope {
            Some(scope) => scope.discover(ws_ctx, config, &mut packs, evidence, edits)?,
            None => None,
        };
        for Check {
            linter,
            pass,
            expand,
        } in packs
        {
            let observe = |ctx: &WorkspaceContext| {
                self.observe_targets(|target| linter.needs_workspace_target(ctx, target, config));
            };
            let analyze = |ctx: &WorkspaceContext| match pass {
                Some(pass) => pass.finish(ctx),
                None => linter.analyze_workspace(ctx, config),
            };
            let _lspan = info_span!("lintpile::workspace_linter", linter = linter.name()).entered();
            let t0 = Instant::now();
            let analysis = match &companions {
                Some(shared) if expand => {
                    scoped_graph_checks(ws_ctx, config, linter, observe, analyze, shared, evidence)?
                }
                _ => {
                    observe(ws_ctx);
                    analyze(ws_ctx)
                }
            };
            evidence.input_gaps.merge(analysis.input_gaps);
            evidence.partial_inventories += usize::from(analysis.inventory == Inventory::Partial);
            if let Ok(mut guard) = linter_timings.lock() {
                *guard.entry(linter.name().to_string()).or_default() += t0.elapsed();
            }
            for mut diag in analysis.diagnostics {
                if let Some(sev) = config.effective_severity(&diag.rule_id, diag.severity) {
                    diag.severity = sev;
                    all_diagnostics.push(diag);
                }
            }
        }
        Ok(self.unresolved_targets())
    }
}

impl<'a> GraphScope<'a> {
    fn deleted(self) -> &'a [Utf8PathBuf] {
        match self {
            Self::Paths => &[],
            Self::Changes(paths) => paths,
            Self::Snapshot(view) => &view.deleted,
        }
    }

    fn selected(self, ctx: &'a WorkspaceContext) -> impl Iterator<Item = &'a Utf8Path> {
        ctx.files
            .iter()
            .map(|file| file.rel_path.as_path())
            .chain(self.deleted().iter().map(Utf8PathBuf::as_path))
    }

    fn discover(
        self,
        ctx: &'a WorkspaceContext,
        config: &LintpileConfig,
        packs: &mut [Check<'_>],
        evidence: &mut WorkspaceEvidence,
        edits: bool,
    ) -> Result<Option<Companions<'a>>> {
        // Only selected or deleted paths can activate a graph, never another
        // graph's companions. Decide once before visiting the workspace.
        let mut active = Vec::new();
        for pack in packs {
            if self.selected(ctx).any(|path| {
                pack.linter
                    .graph_input(path, config)
                    .is_some_and(lintpile_core::GraphInput::activates)
            }) {
                pack.expand = true;
                active.push(pack.linter);
            }
        }
        if active.is_empty() && !edits {
            return Ok(None);
        }
        // A range deletion may have been restored on disk. Keep its key
        // selected, but let the normal companion walk supply current bytes
        // unless the file pass already observed them.
        let mut selected: BTreeSet<_> = ctx
            .files
            .iter()
            .map(|file| file.rel_path.as_path())
            .collect();
        let paths = match self {
            // Extraction already applied workspace filters and graph selection.
            // Walking the temporary copy would apply unrelated ignore files.
            Self::Snapshot(view) => view
                .companion_paths()
                .map(|path| (view.root.join(path), path.to_owned()))
                .collect(),
            Self::Paths | Self::Changes(_) => {
                let filter =
                    PathFilter::compile(&config.workspace.include, &config.workspace.exclude)?;
                discover_targets(&ctx.root, &[], &filter, evidence, |path| {
                    (edits && ByteRoles::is_model(path)
                        || active
                            .iter()
                            .any(|linter| linter.graph_input(path, config).is_some()))
                        && !selected.contains(path)
                })?
            }
        };
        if edits {
            for (abs, rel) in &paths {
                if !ByteRoles::is_model(rel) {
                    continue;
                }
                evidence.sources.entry(abs.clone()).or_default();
                let file = companion_summary(abs, rel)?;
                if !file.metadata.is_symlink
                    && file.metadata.size <= config.workspace.max_text_read_bytes
                    && let Some(roles) =
                        ByteRoles::from_file(rel, &ctx.read_source_bytes(&file, config)?)
                {
                    evidence.roles.merge(roles);
                }
            }
        }
        selected.extend(self.deleted().iter().map(Utf8PathBuf::as_path));
        Ok(Some(Companions {
            selected,
            paths,
            scope: self,
        }))
    }
}

/// Only candidate paths are shared. Each pack still controls its own inputs.
struct Companions<'a> {
    selected: BTreeSet<&'a Utf8Path>,
    paths: Vec<(Utf8PathBuf, Utf8PathBuf)>,
    scope: GraphScope<'a>,
}

fn companion_summary(abs: &Utf8Path, rel: &Utf8Path) -> Result<WorkspaceFileSummary> {
    let metadata = FileMetadata::from_path(abs)?;
    Ok(WorkspaceFileSummary {
        abs_path: abs.to_owned(),
        rel_path: rel.to_owned(),
        size: usize::try_from(metadata.size)?,
        metadata,
        is_binary: false,
    })
}

/// Keep graph inputs separate from files counted, cached or offered to the fixer.
fn scoped_graph_checks(
    ctx: &WorkspaceContext,
    config: &LintpileConfig,
    linter: &dyn Linter,
    observe: impl FnOnce(&WorkspaceContext),
    analyze: impl FnOnce(&WorkspaceContext) -> WorkspaceAnalysis,
    companions: &Companions<'_>,
    evidence: &mut WorkspaceEvidence,
) -> Result<WorkspaceAnalysis> {
    let selected = &companions.selected;
    let mut files = ctx.files.clone();
    let mut fs = GraphFs::new(Arc::clone(&ctx.fs));
    for (abs_path, rel_path) in &companions.paths {
        if linter.graph_input(rel_path, config).is_none() {
            continue;
        }
        let mut file = companion_summary(abs_path, rel_path)?;
        // Selected files were counted earlier. Several packs can need the same companion.
        let required = linter.file_input(&file.rel_path, config);
        let observation = evidence.sources.entry(file.abs_path.clone()).or_default();
        if required != FileInput::Metadata {
            let source = match observation {
                Some(source) => source,
                None => observation.insert(Companion {
                    observed: companion_state(ctx, &file, config)?,
                    missing: false,
                }),
            };
            if let SourceInput::Bytes(state) = source.observed {
                fs.observe(rel_path, state);
            }
            source.missing |= source.observed.missing(required, || true);
            file.is_binary = matches!(
                source.observed,
                SourceInput::Bytes(TextState::Binary | TextState::OverLimit)
            );
        }
        files.push(file);
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let graph = WorkspaceContext {
        script_calls: ctx.script_calls.clone(),
        root: ctx.root.clone(),
        files,
        fs: fs.finish(),
    };
    observe(&graph);
    if matches!(
        companions.scope,
        GraphScope::Changes(_) | GraphScope::Snapshot(_)
    ) && let Some(results) = linter.analyze_workspace_changes(&graph, config, selected)
    {
        return Ok(results);
    }
    let mut analysis = analyze(&graph);
    analysis.diagnostics.retain(|diag| {
        diag.location.path == "."
            || selected.contains(diag.location.path.as_path())
            || diag
                .related
                .iter()
                .any(|r| selected.contains(r.location.path.as_path()))
    });
    Ok(analysis)
}

/// Check the declared inventory, even if a rule stops at its first bad input.
/// Keep only the classification, not a second copy of the graph in memory.
fn companion_state(
    ctx: &WorkspaceContext,
    file: &WorkspaceFileSummary,
    config: &LintpileConfig,
) -> Result<SourceInput> {
    if file.metadata.is_symlink {
        return Ok(SourceInput::Symlink);
    }
    if file.metadata.size > config.workspace.max_text_read_bytes {
        return Ok(SourceInput::Bytes(TextState::OverLimit));
    }
    let bytes = ctx.read_source_bytes(file, config)?;
    Ok(SourceInput::Bytes(
        if FileContext::is_binary_content(&bytes) {
            TextState::Binary
        } else {
            std::str::from_utf8(&bytes).map_or(TextState::InvalidUtf8, TextState::decoded)
        },
    ))
}

// Sparse, immutable overlay on this run's reader. A scoped graph inherits the
// selected files' evidence and adds only its own classified companions.
pub(super) struct GraphFs {
    inner: Arc<dyn ReadOnlyFs>,
    unavailable: BTreeSet<Utf8PathBuf>,
}

impl GraphFs {
    pub(super) fn new(inner: Arc<dyn ReadOnlyFs>) -> Self {
        Self {
            inner,
            unavailable: BTreeSet::new(),
        }
    }

    pub(super) fn observe(&mut self, path: &Utf8Path, state: TextState) {
        if matches!(state, TextState::InvalidUtf8 | TextState::Utf8WithNul) {
            self.unavailable.insert(path.to_owned());
        }
    }

    pub(super) fn finish(self) -> Arc<dyn ReadOnlyFs> {
        if self.unavailable.is_empty() {
            self.inner
        } else {
            Arc::new(self)
        }
    }
}

impl ReadOnlyFs for GraphFs {
    fn graph_text_unavailable(&self, path: &Utf8Path) -> bool {
        self.unavailable.contains(path) || self.inner.graph_text_unavailable(path)
    }
    fn exists(&self, path: &Utf8Path) -> bool {
        self.inner.exists(path)
    }
    fn metadata(&self, path: &Utf8Path) -> Result<FileMetadata> {
        self.inner.metadata(path)
    }
    fn read_bytes(&self, path: &Utf8Path) -> Result<Vec<u8>> {
        self.inner.read_bytes(path)
    }
    fn read_prefix(&self, path: &Utf8Path, limit: usize) -> Result<Vec<u8>> {
        self.inner.read_prefix(path, limit)
    }
    fn read_dir(&self, path: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
        self.inner.read_dir(path)
    }
}

#[cfg(test)]
mod text_tests;
