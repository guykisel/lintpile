pub mod autofix;
pub mod cache;
mod catalog;
mod filter;
mod fix_files;
mod provenance;
pub mod rule_tests;
mod scope;
mod workspace;

pub use scope::SelectedInputs;

use std::collections::BTreeMap;
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use filter::{filter_diagnostics, suppressions};
use lintpile_core::fs::{working_targets, WorkingTarget};
use lintpile_core::observation::Observation;
use lintpile_core::{
    Baseline, Diagnostic, FileContext, FileInput, FileMetadata, Linter, LintpileConfig, PathFilter,
    RuleMetadata, SuppressionIndex, WorkspaceFileSummary,
};
use lintpile_telemetry::{FileTiming, RunMetrics, SourceCoverage};
use lintpile_vcs::{ChangeScope, VcsProvider};
use rayon::prelude::*;
use tracing::{debug, info_span};

use crate::autofix::{FixAction, FixNotice, DEFAULT_MAX_FIX_PASSES};
use crate::cache::TextState;

/// Stage complete bytes beside the destination. Callers decide whether to sync,
/// validate the destination and publish with `persist`; dropping aborts the write.
fn stage_replacement(path: &Utf8Path, bytes: &[u8]) -> std::io::Result<tempfile::NamedTempFile> {
    use std::io::Write;
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("missing file parent"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    Ok(tmp)
}

impl TextState {
    fn decoded(text: &str) -> Self {
        if text.as_bytes().contains(&0) {
            Self::Utf8WithNul
        } else {
            Self::Available
        }
    }
}

/// Link metadata is available even on cache hits. Keep it separate from the
/// cached classification of the bytes supplied to file checks.
#[derive(Clone, Copy)]
enum SourceInput {
    Symlink,
    Bytes(TextState),
}

impl SourceInput {
    /// A graph reader rejects links and NUL anywhere. File-only checks
    /// operate on regular files and may use UTF-8 containing a late NUL.
    fn missing(self, required: FileInput, graph: impl FnOnce() -> bool) -> bool {
        match required {
            FileInput::Metadata => false,
            FileInput::Bytes | FileInput::Text => match self {
                Self::Symlink => graph(),
                Self::Bytes(TextState::OverLimit) => true,
                Self::Bytes(TextState::Available) => false,
                Self::Bytes(TextState::Binary | TextState::InvalidUtf8) => {
                    required == FileInput::Text
                }
                Self::Bytes(TextState::Utf8WithNul) => required == FileInput::Text && graph(),
            },
        }
    }

    fn record(self, coverage: &mut SourceCoverage) {
        match self {
            Self::Symlink => coverage.symlink += 1,
            Self::Bytes(TextState::Available) => {}
            Self::Bytes(TextState::OverLimit) => coverage.over_limit += 1,
            Self::Bytes(TextState::Binary | TextState::Utf8WithNul) => coverage.binary += 1,
            Self::Bytes(TextState::InvalidUtf8) => coverage.invalid_utf8 += 1,
        }
    }
}

/// Options controlling a single lintpile execution pass.
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct RunOptions {
    /// Invalid target evidence with no effective override. Not a file read failure.
    pub unresolved_targets: std::collections::BTreeSet<String>,
    /// Explicit paths (files or directories) to analyze; empty means workspace root.
    pub paths: Vec<Utf8PathBuf>,
    /// Optional VCS change scope (`--changed`, `--staged`, `--since`, `--changelist`).
    pub change_scope: Option<ChangeScope>,
    /// Pin the same exact submission used to resolve the staged policy.
    pub submission: Option<Arc<lintpile_vcs::Submission>>,
    /// Apply autofixes to disk.
    pub apply_fixes: bool,
    /// Allow applying `FixSafety::Unsafe` fixes when `apply_fixes` is true.
    pub unsafe_fixes: bool,
    /// Preview fixes without writing files.
    pub dry_run: bool,
    /// Include a unified diff. Requires a dry run.
    pub preview_diff: bool,
    /// Maximum bounded autofix passes per file (Ruff convergence pattern).
    pub max_fix_passes: usize,
    /// Optional baseline file to suppress existing findings.
    pub baseline: Option<Baseline>,
    /// Disable incremental disk cache for this run.
    pub no_cache: bool,
    /// Capture scan identity only for a requested baseline snapshot.
    pub record_provenance: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            unresolved_targets: std::collections::BTreeSet::new(),
            paths: Vec::new(),
            change_scope: None,
            submission: None,
            apply_fixes: false,
            unsafe_fixes: false,
            dry_run: false,
            preview_diff: false,
            max_fix_passes: DEFAULT_MAX_FIX_PASSES,
            baseline: None,
            no_cache: false,
            record_provenance: false,
        }
    }
}

/// Planned or applied fix summary for a single file.
#[derive(Debug, Clone)]
pub struct FileFixSummary {
    pub diff: Option<String>,
    pub rel_path: Utf8PathBuf,
    pub edits_applied: usize,
    pub passes: usize,
    pub converged: bool,
    pub oscillated: bool,
    pub dry_run: bool,
}

/// Complete output of an engine run.
#[derive(Debug, Clone)]
pub struct RunResult {
    pub observation: Option<Observation>,
    pub diagnostics: Vec<Diagnostic>,
    pub metrics: RunMetrics,
    pub fix_notices: Vec<FixNotice>,
    pub fix_summaries: Vec<FileFixSummary>,
    pub snapshot: Option<lintpile_vcs::Snapshot>,
    recorded_baseline: Option<Baseline>,
}

/// Core execution engine: file discovery, parallel execution, suppression/baseline filtering,
/// telemetry & Perfetto tracing, and Ruff-style bounded-convergence VCS-aware autofixing.
pub struct Engine {
    watch: Option<(Utf8PathBuf, String)>,
    linters: Vec<Box<dyn Linter>>,
    registered: Option<Vec<RuleMetadata>>,
}

impl Engine {
    pub fn run(
        &self,
        root: &Utf8Path,
        config: &LintpileConfig,
        vcs: &dyn VcsProvider,
        options: &RunOptions,
    ) -> Result<RunResult> {
        let result = self.run_with_fix_report(root, config, vcs, options)?;
        if let Some(issue) = result
            .fix_notices
            .iter()
            .find(|n| n.action == FixAction::Refused)
        {
            anyhow::bail!("{}: {}", issue.file, issue.message);
        }
        Ok(result)
    }

    /// Like `run_with_fix_report`, but let the host reject the selection before writes.
    pub fn run_with_preflight(
        &self,
        root: &Utf8Path,
        config: &LintpileConfig,
        vcs: &dyn VcsProvider,
        options: &RunOptions,
        preflight: impl FnOnce(SelectedInputs<'_>) -> Result<()>,
    ) -> Result<RunResult> {
        ensure!(
            !options.preview_diff || options.dry_run,
            "a diff requires dry-run mode"
        );
        let _run_span = info_span!("lintpile::run", root = %root).entered();
        let run_start = Instant::now();
        let mut metrics = RunMetrics::new_now();

        options.validate_scope()?;
        ensure!(
            self.watch.is_none() || (options.no_cache && !options.apply_fixes),
            "rule observation requires an uncached check"
        );
        let policy = self.scan_policy(config)?;
        let config = policy.as_ref();
        let staged = matches!(options.change_scope, Some(ChangeScope::Staged));
        let mut staged_diagnostics = Vec::new();
        let mut packs = None;
        let snapshot = if staged
            && (options.submission.is_some()
                || vcs.staged_source() != lintpile_vcs::StagedSource::LocalPaths)
        {
            let filter = PathFilter::compile(&config.workspace.include, &config.workspace.exclude)?;
            let owned;
            let submission = if let Some(input) = &options.submission {
                input.as_ref()
            } else {
                owned = vcs.submission()?;
                &owned
            };
            let selected =
                workspace::select(&self.linters, submission.selected_paths(root, &filter)?);
            let graphs = selected
                .iter()
                .map(|pack| move |path: &Utf8Path| pack.linter().graph_input(path, config));
            let view = submission.prepare_with_context(
                root,
                &filter,
                graphs,
                Some(&workspace::edit_context(config)),
            )?;
            packs = Some(selected);
            staged_diagnostics = self.staged_checks(&view, config)?;
            Some(view.into_snapshot())
        } else {
            None
        };
        let root = snapshot.as_ref().map_or(root, |view| view.root.as_path());
        let mut evidence = workspace::WorkspaceEvidence::default();
        let working;
        let (mut files, graph_scope) = if let Some(view) = &snapshot {
            let files = view
                .paths
                .iter()
                .map(|path| (root.join(path), path.clone()))
                .collect();
            (files, Some(workspace::GraphScope::Snapshot(view)))
        } else {
            let _disc = info_span!("lintpile::discover").entered();
            working = discover_files(root, config, vcs, options, &mut evidence)?;
            let scope = if options.change_scope.is_some() {
                Some(workspace::GraphScope::Changes(&working.deleted))
            } else if !options.paths.is_empty() {
                Some(workspace::GraphScope::Paths)
            } else {
                None
            };
            (working.files, scope)
        };

        let linter_timings: Mutex<BTreeMap<String, Duration>> = Mutex::new(BTreeMap::new());
        let cache_path =
            cache::DiskCache::cache_file_path(root, config.workspace.cache_dir.as_deref());
        files.retain(|(path, _)| path != &cache_path);
        debug!(count = files.len(), "discovered files to analyze");
        let cache =
            if !staged && config.workspace.cache && !options.no_cache && !options.apply_fixes {
                cache::analysis_key(config, &self.linters)
                    .map(|key| cache::AnalysisCache::open(&cache_path, key, graph_scope.is_some()))
            } else {
                None
            };

        let packages = cache
            .as_ref()
            .filter(|_| config.workspace.cache_package_imports)
            .map(|cache| cache.packages(root));
        let packs =
            packs.unwrap_or_else(|| workspace::working_packs(&self.linters, graph_scope, &files));
        let workspace = workspace::Checks::new(
            &packs,
            config,
            &options.unresolved_targets,
            packages.as_ref(),
        );
        let file_outputs: Vec<FileAnalysisOutput> = files
            .par_iter()
            .map(|(abs_path, rel_path)| {
                self.analyze_single_file(
                    abs_path,
                    rel_path,
                    config,
                    cache.as_ref(),
                    &workspace,
                    &linter_timings,
                )
            })
            .collect::<Result<_>>()?;

        // Release the loaded cache before expanding graphs, but defer publication.
        let calls = lintpile_core::script::ScriptCalls::default();
        let pending_cache = cache.and_then(|cache| cache.finish_files(root, config, &calls));
        metrics.source_coverage = self.source_coverage(&file_outputs, config);
        metrics.source_coverage.unresolved_targets = workspace.unresolved_targets();
        let provenance = provenance::capture(
            self,
            config,
            vcs.kind(),
            options,
            metrics.source_coverage,
            &file_outputs,
        )?;
        let observation = self.watch.as_ref().map(|_| filter::collect(&file_outputs));
        let (mut all_diagnostics, ws_ctx, mut fix_candidates) = aggregate_file_outputs(
            root,
            file_outputs,
            options.apply_fixes,
            &mut metrics,
            calls.clone(),
        );

        let file_diagnostics = all_diagnostics.len();
        all_diagnostics.extend(staged_diagnostics);
        // Expanded inventories can expose another target requirement. Count
        // each target only once, before the final baseline completeness gate.
        metrics.source_coverage.unresolved_targets = workspace.finish(
            &ws_ctx,
            &mut evidence,
            graph_scope,
            &linter_timings,
            &mut all_diagnostics,
        )?;

        evidence.protect(
            &mut all_diagnostics[..file_diagnostics],
            &mut fix_candidates,
        );

        // No file-local edit context for submission and workspace diagnostics.
        autofix::assess_proposals(
            None,
            config,
            &self.linters,
            &mut all_diagnostics[file_diagnostics..],
        );
        drop(ws_ctx);

        // Only workspace analysis knows which companions were actually included.
        evidence.preflight(&files, snapshot.as_ref(), preflight)?;

        if let Some(updated_cache) = pending_cache {
            updated_cache.publish(&cache_path, root, config, &calls, packages);
        }

        evidence.record(&mut metrics);

        apply_baseline_and_sort(
            &mut all_diagnostics,
            options.baseline.as_ref(),
            &mut metrics,
        );

        let (fix_summaries, fix_notices) = if options.apply_fixes && !fix_candidates.is_empty() {
            self.apply_converged_fixes(fix_candidates, config, vcs, options, &mut metrics)
        } else {
            (Vec::new(), Vec::new())
        };

        finalize_metrics(&all_diagnostics, linter_timings, run_start, &mut metrics);

        Ok(RunResult {
            observation,
            recorded_baseline: provenance
                .filter(|_| !metrics.source_coverage.incomplete())
                .map(|evidence| Baseline {
                    provenance: Some(evidence),
                    ..Baseline::from_diagnostics(&all_diagnostics)
                }),
            snapshot,
            diagnostics: all_diagnostics,
            metrics,
            fix_summaries,
            fix_notices,
        })
    }

    fn analyze_single_file(
        &self,
        abs_path: &Utf8Path,
        rel_path: &Utf8Path,
        config: &LintpileConfig,
        cache: Option<&cache::AnalysisCache>,
        workspace: &workspace::Checks<'_>,
        linter_timings: &Mutex<BTreeMap<String, Duration>>,
    ) -> Result<FileAnalysisOutput> {
        let _file_span = info_span!("lintpile::file", path = %rel_path).entered();
        let file_start = Instant::now();

        let metadata = FileMetadata::from_path(abs_path)?;

        let skipped_large =
            !metadata.is_symlink && metadata.size > config.workspace.max_text_read_bytes;
        let bytes = read_file_guarded(abs_path, &metadata, skipped_large)?;
        // A hit only caches file diagnostics. Workspace facts belong to this run.
        if !metadata.is_symlink && !skipped_large {
            workspace.observe(rel_path, &bytes);
        }
        let byte_len = bytes.len();
        let content_hash = cache::DiskCache::file_fingerprint(&bytes, &metadata);

        if let Some(cache) = cache
            && let Some(hit) = lookup_cache_hit(
                abs_path,
                rel_path,
                &content_hash,
                &metadata,
                cache,
                file_start,
            )
        {
            return Ok(hit);
        }

        let mut ctx = FileContext::from_bytes_with_meta(
            abs_path.to_path_buf(),
            rel_path.to_path_buf(),
            bytes,
            metadata.clone(),
        );
        let text_state = if skipped_large {
            ctx.is_binary = true;
            ctx.text = None;
            ctx.line_index = None;
            TextState::OverLimit
        } else if ctx.is_binary {
            TextState::Binary
        } else {
            ctx.text()
                .map_or(TextState::InvalidUtf8, TextState::decoded)
        };
        if let Some((path, id)) = &self.watch
            && path == rel_path
        {
            ctx.watch_rule(id);
        }
        let suppressions = suppressions(&ctx, &self.linters, config);
        let raw_diags = self.run_file_linters(&ctx, config, linter_timings);
        let proposed = ctx
            .watched_rule()
            .map_or(0, |id| filter::count(id, &raw_diags));
        let (mut kept, suppressed_by_rule) =
            filter_diagnostics(raw_diags, config, suppressions.as_ref());

        let observation = filter::filtered(&ctx, proposed, &kept, &suppressed_by_rule);
        let has_applicable_fix = kept.iter().any(|d| d.fix.is_some());
        // Batch planning uses original proposals, not individual report eligibility.
        let source = (!metadata.is_symlink && !skipped_large).then_some(&ctx);
        autofix::assess_proposals(source, config, &self.linters, &mut kept);
        let summary = WorkspaceFileSummary {
            abs_path: ctx.abs_path,
            rel_path: ctx.rel_path,
            is_binary: ctx.is_binary,
            size: byte_len,
            metadata,
        };
        if let Some(cache) = cache
            && let Ok(mut guard) = cache.next.lock()
        {
            guard.insert(
                rel_path,
                content_hash.clone(),
                &summary,
                text_state,
                kept.clone(),
                suppressed_by_rule.clone(),
            );
        }

        Ok(FileAnalysisOutput {
            observation,
            summary,
            diagnostics: kept,
            suppressed_by_rule,
            duration_ms: u64::try_from(file_start.elapsed().as_millis()).unwrap_or(u64::MAX),
            content_hash,
            has_applicable_fix,
            cache_hit: false,
            text_state,
        })
    }

    fn source_coverage(
        &self,
        outputs: &[FileAnalysisOutput],
        config: &LintpileConfig,
    ) -> SourceCoverage {
        let mut coverage = SourceCoverage {
            max_text_read_bytes: config.workspace.max_text_read_bytes,
            ..SourceCoverage::default()
        };
        for out in outputs {
            let path = &out.summary.rel_path;
            let source = if out.summary.metadata.is_symlink {
                SourceInput::Symlink
            } else if out.text_state == TextState::Available {
                continue;
            } else {
                SourceInput::Bytes(out.text_state)
            };
            if self.linters.iter().any(|linter| {
                source.missing(linter.file_input(path, config), || {
                    linter.graph_input(path, config).is_some()
                })
            }) {
                source.record(&mut coverage);
            }
        }
        coverage
    }

    fn run_file_linters(
        &self,
        ctx: &FileContext,
        config: &LintpileConfig,
        linter_timings: &Mutex<BTreeMap<String, Duration>>,
    ) -> Vec<Diagnostic> {
        let mut raw_diags = Vec::new();
        for linter in &self.linters {
            let _lspan = info_span!("lintpile::linter", linter = linter.name()).entered();
            let t0 = Instant::now();
            let diags = linter.check_file(ctx, config);
            if let Ok(mut guard) = linter_timings.lock() {
                *guard.entry(linter.name().to_string()).or_default() += t0.elapsed();
            }
            raw_diags.extend(diags);
        }
        raw_diags
    }

    fn staged_checks(
        &self,
        view: &lintpile_vcs::PreparedSnapshot<'_>,
        config: &LintpileConfig,
    ) -> Result<Vec<Diagnostic>> {
        let mut diagnostics = Vec::new();
        for linter in &self.linters {
            for path in view.replaced_symlinks() {
                diagnostics.extend(linter.check_replaced_symlink(path, config));
            }
            let rules = linter.git_attribute_rules(config);
            if rules.text.is_none() && rules.filter.is_none() {
                continue;
            }
            let (text, filters) = view.git_attribute_files(
                rules.text.as_ref().map_or(&[][..], |rule| rule.extensions),
                rules.filter.as_ref().map(|rule| rule.driver),
            )?;
            if let Some(rule) = rules.text {
                diagnostics.extend(text.iter().filter_map(rule.check));
            }
            if let Some(rule) = rules.filter {
                diagnostics.extend(filters.iter().filter_map(rule.check));
            }
        }
        Ok(filter_diagnostics(diagnostics, config, None).0)
    }
}

fn read_file_guarded(
    abs_path: &Utf8Path,
    metadata: &FileMetadata,
    skipped_large: bool,
) -> Result<Vec<u8>> {
    if skipped_large || metadata.is_symlink {
        return Ok(Vec::new());
    }
    fs::read(abs_path).with_context(|| format!("cannot read {abs_path}"))
}

fn lookup_cache_hit(
    abs_path: &Utf8Path,
    rel_path: &Utf8Path,
    content_hash: &str,
    metadata: &FileMetadata,
    cache: &cache::AnalysisCache,
    file_start: Instant,
) -> Option<FileAnalysisOutput> {
    let cached = cache.loaded.get(rel_path, content_hash)?;
    let summary = WorkspaceFileSummary {
        abs_path: abs_path.to_path_buf(),
        rel_path: rel_path.to_path_buf(),
        is_binary: matches!(cached.text_state, TextState::Binary | TextState::OverLimit),
        size: cached.size,
        metadata: metadata.clone(),
    };
    if let Ok(mut guard) = cache.next.lock() {
        guard.insert(
            rel_path,
            content_hash.to_string(),
            &summary,
            cached.text_state,
            cached.diagnostics.clone(),
            cached.suppressed_by_rule.clone(),
        );
    }
    Some(FileAnalysisOutput {
        observation: None,
        summary,
        diagnostics: cached.diagnostics.clone(),
        suppressed_by_rule: cached.suppressed_by_rule.clone(),
        duration_ms: u64::try_from(file_start.elapsed().as_millis()).unwrap_or(u64::MAX),
        content_hash: content_hash.to_owned(),
        has_applicable_fix: cached.diagnostics.iter().any(|d| d.fix.is_some()),
        cache_hit: true,
        text_state: cached.text_state,
    })
}

type FixCandidate = (Utf8PathBuf, Utf8PathBuf, FileMetadata, String);

fn aggregate_file_outputs(
    root: &Utf8Path,
    file_outputs: Vec<FileAnalysisOutput>,
    apply_fixes: bool,
    metrics: &mut RunMetrics,
    script_calls: lintpile_core::script::ScriptCalls,
) -> (
    Vec<Diagnostic>,
    lintpile_core::WorkspaceContext,
    Vec<FixCandidate>,
) {
    let mut all_diagnostics = Vec::new();
    let mut ws_summaries = Vec::with_capacity(file_outputs.len());
    let mut fs =
        workspace::GraphFs::new(Arc::new(lintpile_core::OsReadOnlyFs::new(root.to_owned())));
    let mut file_timings = Vec::with_capacity(file_outputs.len());
    let mut fix_candidates = Vec::new();

    for out in file_outputs {
        metrics.files_scanned += 1;
        metrics.bytes_read += out.summary.size as u64;
        metrics.files_skipped_binary += usize::from(out.summary.is_binary);
        metrics.files_skipped_large += usize::from(out.text_state == TextState::OverLimit);
        if out.cache_hit {
            metrics.cache_hits += 1;
        } else {
            metrics.cache_misses += 1;
        }
        for (rule, count) in out.suppressed_by_rule {
            metrics.record_suppressed(rule, count);
        }
        file_timings.push(FileTiming {
            path: out.summary.rel_path.to_string(),
            duration_ms: out.duration_ms,
        });
        if apply_fixes && out.has_applicable_fix && !out.summary.metadata.is_symlink {
            fix_candidates.push((
                out.summary.abs_path.clone(),
                out.summary.rel_path.clone(),
                out.summary.metadata.clone(),
                out.content_hash,
            ));
        }
        fs.observe(&out.summary.rel_path, out.text_state);
        ws_summaries.push(out.summary);
        all_diagnostics.extend(out.diagnostics);
    }

    file_timings.sort_by(|a, b| b.duration_ms.cmp(&a.duration_ms).then(a.path.cmp(&b.path)));
    file_timings.truncate(5);
    metrics.slowest_files = file_timings;
    let ctx = lintpile_core::WorkspaceContext {
        script_calls,
        root: root.to_owned(),
        files: ws_summaries,
        fs: fs.finish(),
    };
    (all_diagnostics, ctx, fix_candidates)
}

fn apply_baseline_and_sort(
    all_diagnostics: &mut Vec<Diagnostic>,
    baseline: Option<&Baseline>,
    metrics: &mut RunMetrics,
) {
    if let Some(base) = baseline {
        base.filter_with(all_diagnostics, |d| metrics.record_baselined(&d.rule_id));
    }
    all_diagnostics.sort_by(|a, b| {
        a.location
            .path
            .cmp(&b.location.path)
            .then_with(|| {
                a.location
                    .line_col
                    .map(|l| (l.line, l.column))
                    .cmp(&b.location.line_col.map(|l| (l.line, l.column)))
            })
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });
}

fn finalize_metrics(
    all_diagnostics: &[Diagnostic],
    linter_timings: Mutex<BTreeMap<String, Duration>>,
    run_start: Instant,
    metrics: &mut RunMetrics,
) {
    metrics.diagnostics_total = all_diagnostics.len();
    for d in all_diagnostics {
        metrics.record_diagnostic(&d.rule_id, d.severity);
    }
    if let Ok(timings) = linter_timings.into_inner() {
        for (linter, dur) in timings {
            metrics.record_linter_duration(&linter, dur);
        }
    }
    metrics.set_total_duration(run_start.elapsed());
}

struct FileAnalysisOutput {
    observation: Option<Box<Observation>>,
    summary: WorkspaceFileSummary,
    diagnostics: Vec<Diagnostic>,
    suppressed_by_rule: BTreeMap<String, usize>,
    duration_ms: u64,
    content_hash: String,
    has_applicable_fix: bool,
    cache_hit: bool,
    text_state: TextState,
}

fn discover_files(
    root: &Utf8Path,
    config: &LintpileConfig,
    vcs: &dyn VcsProvider,
    options: &RunOptions,
    evidence: &mut workspace::WorkspaceEvidence,
) -> Result<scope::Discovery> {
    let filter = PathFilter::compile(&config.workspace.include, &config.workspace.exclude)?;

    if let Some(scope) = &options.change_scope {
        return scope::discover_changes(root, vcs, scope, &filter, options.apply_fixes);
    }

    let mut results = discover_targets(root, &options.paths, &filter, evidence, |_| true)?;
    results.sort_by(|a, b| a.1.cmp(&b.1));
    results.dedup_by(|a, b| a.1 == b.1);
    Ok(scope::Discovery {
        files: results,
        deleted: Vec::new(),
    })
}

fn discover_targets(
    root: &Utf8Path,
    paths: &[Utf8PathBuf],
    filter: &PathFilter,
    evidence: &mut workspace::WorkspaceEvidence,
    keep: impl Fn(&Utf8Path) -> bool,
) -> Result<Vec<(Utf8PathBuf, Utf8PathBuf)>> {
    let mut results = Vec::new();
    let mut select = |path: Utf8PathBuf| {
        let rel = path.strip_prefix(root).unwrap_or(&path);
        if filter.matches(rel) && keep(rel) {
            let rel = rel.to_owned();
            results.push((path, rel));
        }
    };
    for target in working_targets(root, paths)? {
        match target {
            WorkingTarget::Entry(path) => select(path),
            WorkingTarget::Walk(dir) => scope::walk_directory(&dir, evidence, &mut select)?,
        }
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use lintpile_files::FilesLinter;
    use lintpile_smells::SmellsLinter;
    use lintpile_vcs::FsProvider;
    use tempfile::tempdir;

    use super::*;

    #[cfg(any(unix, windows))]
    pub(super) fn create_file_link(target: &std::path::Path, link: &std::path::Path) -> bool {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        if let Err(error) = std::os::windows::fs::symlink_file(target, link) {
            if error.raw_os_error() == Some(1314) {
                // ERROR_PRIVILEGE_NOT_HELD
                eprintln!("Skipping symlink test: {error}");
                return false;
            }
            panic!("creating symlink: {error}");
        }
        true
    }

    #[test]
    fn relative_working_root_stops_ancestor_checks_at_the_project() -> Result<()> {
        let targets = working_targets(Utf8Path::new("."), &["Cargo.toml".into()])?;
        assert!(targets.contains(&WorkingTarget::Entry("./Cargo.toml".into())));
        Ok(())
    }

    #[test]
    fn directory_aliases_schedule_one_walk_and_leaf_links_stay_entries() -> Result<()> {
        let dir = tempdir()?;
        let root = Utf8Path::from_path(dir.path()).unwrap();
        let sub = root.join("sub");
        fs::create_dir(&sub)?;
        let targets = working_targets(root, &["sub".into(), "sub/../sub".into()])?;
        assert_eq!(
            targets.into_iter().collect::<Vec<_>>(),
            [WorkingTarget::Walk(sub)]
        );
        let link = root.join("link");
        if create_file_link(root.join("missing").as_std_path(), link.as_std_path()) {
            let targets = working_targets(root, &["link".into()])?;
            assert!(targets.contains(&WorkingTarget::Entry(link)));
        }
        Ok(())
    }

    #[test]
    fn offline_submission_matches_filesystem_without_editing_local_bytes() -> Result<()> {
        use lintpile_vcs::{Manifest, Submission};
        let dir = tempdir()?;
        let root = Utf8PathBuf::try_from(dir.path().to_owned())?;
        let name = "case with spaces.rs";
        let source = b"fn main() {}";
        let local = root.join(name);
        fs::write(&local, source)?;
        let fs_provider = FsProvider::new(root.clone());
        let engine = Engine::new(vec![Box::new(FilesLinter::new())]);
        let cfg = LintpileConfig::default();
        let options = RunOptions {
            no_cache: true,
            ..RunOptions::default()
        };
        let normalize = |result: RunResult| {
            result
                .diagnostics
                .into_iter()
                .map(|d| (d.rule_id, d.location.path, d.message))
                .collect::<Vec<_>>()
        };
        let full = normalize(engine.run(&root, &cfg, &fs_provider, &options)?);
        assert!(full.iter().any(|(id, _, _)| id == "files/final-newline"));
        fs::write(&local, "fn main() {}\n")?;
        let submission = Submission::from_manifests(
            &root,
            Manifest::new(),
            Manifest::from([(name.into(), source.to_vec())]),
        )?;
        let mut staged = RunOptions {
            change_scope: Some(ChangeScope::Staged),
            submission: Some(Arc::new(submission)),
            ..options
        };
        assert_eq!(
            normalize(engine.run(&root, &cfg, &fs_provider, &staged)?),
            full
        );
        staged.apply_fixes = true;
        assert!(engine.run(&root, &cfg, &fs_provider, &staged).is_err());
        assert_eq!(fs::read(local)?, b"fn main() {}\n");
        Ok(())
    }

    #[test]
    fn end_to_end_multi_pass_autofix_converges_cleanly() {
        let dir = tempdir().unwrap();
        let root = Utf8PathBuf::from_path_buf(dir.path().to_path_buf()).unwrap();

        let sample = root.join("demo.rs");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        // Nested dbg!(dbg!(7)) requires 2 passes to converge cleanly!
        bytes.extend_from_slice(b"fn f() -> i32 {\r\n    dbg!(dbg!(7))\r\n}");
        fs::write(&sample, bytes).unwrap();

        let yaml = r"
id: smells/rust-dbg-macro
language: Rust
severity: warning
message: Avoid `dbg!`
rule:
  pattern: dbg!($$$EXPR)
fix: $$$EXPR
lintpile:
  safety: safe
";
        let engine = Engine::new(vec![
            Box::new(FilesLinter::new()),
            Box::new(SmellsLinter::from_yaml_str(yaml).unwrap()),
        ]);
        let vcs = FsProvider::new(root.clone());
        let cfg = LintpileConfig::default();

        let res = engine
            .run(
                &root,
                &cfg,
                &vcs,
                &RunOptions {
                    apply_fixes: true,
                    unsafe_fixes: true,
                    ..RunOptions::default()
                },
            )
            .unwrap();
        assert!(res.diagnostics.len() >= 4);
        assert!(res.metrics.fixes_applied > 0);
        assert_eq!(res.fix_summaries.len(), 1);
        assert!(res.fix_summaries[0].converged);
        assert!(res.fix_summaries[0].passes >= 2);

        let after = fs::read_to_string(&sample).unwrap();
        assert_eq!(after, "fn f() -> i32 {\n    7\n}\n");

        // Metamorphic post-fix parse validity: fixed Rust file must remain syntactically valid!
        assert_eq!(
            lintpile_smells::file_has_syntax_errors(Utf8Path::new("demo.rs"), &after),
            Some(false)
        );

        // Re-running should now be 100% clean and hit incremental cache on second run!
        let mut cached_cfg = cfg;
        cached_cfg.workspace.cache_dir = Some(root.join(".test-cache"));
        let verify1 = engine
            .run(&root, &cached_cfg, &vcs, &RunOptions::default())
            .unwrap();
        assert!(
            verify1.diagnostics.is_empty(),
            "leftover diags: {:?}",
            verify1.diagnostics
        );
        assert_eq!(verify1.metrics.cache_misses, 1);

        let verify2 = engine
            .run(&root, &cached_cfg, &vcs, &RunOptions::default())
            .unwrap();
        assert_eq!(verify2.metrics.cache_hits, 1);
    }

    #[test]
    fn metamorphic_trivia_invariance_lf_vs_crlf_preserves_yaml_diagnostics() {
        let yaml = r"
id: smells/rust-tautological-assert
language: Rust
severity: warning
message: Tautological assert
rule:
  pattern: assert_eq!($X, $X)
";
        let linter = SmellsLinter::from_yaml_str(yaml).unwrap();
        let cfg = LintpileConfig::default();
        let lf = FileContext::from_bytes(
            Utf8PathBuf::from("t.rs"),
            Utf8PathBuf::from("t.rs"),
            b"fn t() {\n    let a = 1;\n    assert_eq!(a, a);\n}\n".to_vec(),
        );
        let crlf = FileContext::from_bytes(
            Utf8PathBuf::from("t.rs"),
            Utf8PathBuf::from("t.rs"),
            b"fn t() {\r\n    let a = 1;\r\n    assert_eq!(a, a);\r\n}\r\n".to_vec(),
        );
        let d_lf = linter.check_file(&lf, &cfg);
        let d_crlf = linter.check_file(&crlf, &cfg);
        assert_eq!(d_lf.len(), 1);
        assert_eq!(d_crlf.len(), 1);
        assert_eq!(d_lf[0].rule_id, d_crlf[0].rule_id);
        assert_eq!(d_lf[0].location.line_col, d_crlf[0].location.line_col);
    }
}
