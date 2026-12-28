//! Expand graph dependencies without changing the selected paths for file checks.
use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    Diagnostic, FileContext, FileMetadata, Linter, LintpileConfig, OsReadOnlyFs, PathFilter,
    WorkspaceContext, WorkspaceFileSummary,
};
use tracing::info_span;

use crate::{cache::TextState, discover_walk_target, Engine, SourceInput};

#[derive(Clone, Copy)]
pub(super) enum GraphScope<'a> {
    Paths,
    Changes(&'a [Utf8PathBuf]),
}

impl Engine {
    /// Return one classification per distinct graph-only source.
    pub(super) fn run_workspace_checks(
        &self,
        root: &Utf8Path,
        ws_summaries: Vec<WorkspaceFileSummary>,
        scope: Option<GraphScope<'_>>,
        config: &LintpileConfig,
        linter_timings: &Mutex<BTreeMap<String, Duration>>,
        all_diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<BTreeMap<Utf8PathBuf, SourceInput>> {
        let mut sources = BTreeMap::new();
        let _ws_span = info_span!("lintpile::workspace").entered();
        let ws_ctx = WorkspaceContext {
            root: root.to_path_buf(),
            files: ws_summaries,
            fs: Arc::new(OsReadOnlyFs::new(root.to_path_buf())),
        };
        for linter in &self.linters {
            let _lspan = info_span!("lintpile::workspace_linter", linter = linter.name()).entered();
            let t0 = Instant::now();
            let ws_diags = if let Some(scope) = &scope {
                scoped_graph_checks(&ws_ctx, config, linter.as_ref(), scope, &mut sources)?
            } else {
                linter.check_workspace(&ws_ctx, config)
            };
            if let Ok(mut guard) = linter_timings.lock() {
                *guard.entry(linter.name().to_string()).or_default() += t0.elapsed();
            }
            for mut diag in ws_diags {
                if let Some(sev) = config.effective_severity(&diag.rule_id, diag.severity) {
                    diag.severity = sev;
                    all_diagnostics.push(diag);
                }
            }
        }
        Ok(sources)
    }
}

/// Keep graph inputs separate from files counted, cached or offered to the fixer.
fn scoped_graph_checks(
    ctx: &WorkspaceContext,
    config: &LintpileConfig,
    linter: &dyn Linter,
    scope: &GraphScope<'_>,
    sources: &mut BTreeMap<Utf8PathBuf, SourceInput>,
) -> Result<Vec<Diagnostic>> {
    let deleted = match scope {
        GraphScope::Paths => &[][..],
        GraphScope::Changes(paths) => *paths,
    };
    if !ctx
        .files
        .iter()
        .any(|file| linter.needs_workspace_manifest(&file.rel_path, config))
        && !deleted
            .iter()
            .any(|path| linter.needs_workspace_manifest(path, config))
    {
        return Ok(linter.check_workspace(ctx, config));
    }
    let selected: BTreeSet<_> = ctx
        .files
        .iter()
        .map(|file| file.rel_path.as_path())
        .chain(deleted.iter().map(Utf8PathBuf::as_path))
        .collect();
    let filter = PathFilter::compile(&config.workspace.include, &config.workspace.exclude)?;
    let mut paths = Vec::new();
    discover_walk_target(&ctx.root, &ctx.root, &filter, &mut paths)?;
    let mut files = ctx.files.clone();
    for (abs_path, rel_path) in paths {
        if !linter.needs_workspace_manifest(&rel_path, config)
            || selected.contains(rel_path.as_path())
        {
            continue;
        }
        let metadata = FileMetadata::from_path(&abs_path)?;
        let mut file = WorkspaceFileSummary {
            abs_path,
            rel_path,
            size: usize::try_from(metadata.size)?,
            metadata,
            is_binary: false,
        };
        // Selected files were counted earlier. Several packs can need the same companion.
        if linter.expects_source(&file.rel_path, config) {
            let state = match sources.entry(file.rel_path.clone()) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => *entry.insert(companion_state(ctx, &file, config)?),
            };
            file.is_binary = matches!(
                state,
                SourceInput::Bytes(TextState::Binary | TextState::OverLimit)
            );
        }
        files.push(file);
    }
    files.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    let graph = WorkspaceContext {
        root: ctx.root.clone(),
        files,
        fs: Arc::clone(&ctx.fs),
    };
    if matches!(scope, GraphScope::Changes(_))
        && let Some(results) = linter.check_workspace_changes(&graph, config, &selected)
    {
        return Ok(results);
    }
    let mut diagnostics = linter.check_workspace(&graph, config);
    diagnostics.retain(|diag| {
        diag.location.path == "."
            || selected.contains(diag.location.path.as_path())
            || diag
                .related
                .iter()
                .any(|r| selected.contains(r.location.path.as_path()))
    });
    Ok(diagnostics)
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
