//! Evidence for baseline reductions, independent of cache hits and report formatting.
use anyhow::{ensure, Result};
use lintpile_core::baseline::{Provenance, ScanScope};
use lintpile_core::{Baseline, LintpileConfig, VcsSetting};
use serde::Serialize;

use super::{Engine, FileAnalysisOutput, RunOptions, RunResult};

impl RunResult {
    /// Counts and provenance frozen together before report consumers can edit
    /// diagnostics. Absent for unrecorded or incomplete scans. A scoped record
    /// is suitable for enforcement, not necessarily for reducing allowances.
    pub fn recorded_baseline(&self) -> Option<&Baseline> {
        self.recorded_baseline.as_ref()
    }
}

fn digest(value: &impl Serialize) -> Result<String> {
    Ok(blake3::hash(&serde_json::to_vec(value)?)
        .to_hex()
        .to_string())
}

pub(super) fn capture(
    engine: &Engine,
    config: &LintpileConfig,
    provider: VcsSetting,
    options: &RunOptions,
    coverage: lintpile_telemetry::SourceCoverage,
    outputs: &[FileAnalysisOutput],
) -> Result<Option<Provenance>> {
    if !options.record_provenance || coverage.incomplete() {
        return Ok(None);
    }
    ensure!(
        options.baseline.is_none() && !options.apply_fixes,
        "baseline provenance requires an unfiltered check"
    );
    let scope = if options.change_scope.is_some() {
        ScanScope::Changes
    } else if !options.paths.is_empty() {
        ScanScope::Paths
    } else {
        ScanScope::Workspace
    };
    let workspace = &config.workspace;
    let packs: Vec<_> = engine
        .linters()
        .iter()
        .map(|l| (l.name(), l.cache_key()))
        .collect();
    // Full discovery sorts by relative path. Hash the actual selection to catch
    // changed ignore files, even when an omitted path emitted no diagnostics.
    let mut inventory = blake3::Hasher::new();
    let mut filters = blake3::Hasher::new();
    filters.update(&serde_json::to_vec(&(
        &workspace.include,
        &workspace.exclude,
    ))?);
    for file in outputs {
        let path = file.summary.rel_path.as_str().as_bytes();
        inventory.update(path).update(&[0]);
        // An empty path is impossible. Use it to frame rule exclusions at
        // this path without changing the digest of unaffected inventories.
        for pack in engine.linters() {
            for rule in pack.baseline_exclusions(&file.summary, config) {
                inventory
                    .update(&[0])
                    .update(&serde_json::to_vec(rule)?)
                    .update(&[0]);
            }
        }
        if !file.suppressed_by_rule.is_empty() {
            // A suppression can move to a different finding without changing totals.
            filters
                .update(path)
                .update(&[0])
                .update(file.content_hash.as_bytes());
        }
    }
    let configuration = (
        &config.policy,
        &config.linters,
        &config.rules,
        provider,
        workspace.detect_targets,
        workspace.max_text_read_bytes,
    );
    Ok(Some(Provenance {
        scope,
        // Preserve existing provenance when no tag policy is configured.
        configuration: if config.rule_tags.is_empty() {
            digest(&configuration)?
        } else {
            digest(&(configuration, &config.rule_tags))?
        },
        targets: digest(&(
            std::env::consts::OS,
            std::env::consts::ARCH,
            &config.targets,
        ))?,
        rules: digest(&(env!("CARGO_PKG_VERSION"), packs, engine.rule_metadata()))?,
        inventory: inventory.finalize().to_hex().to_string(),
        filters: filters.finalize().to_hex().to_string(),
    }))
}
