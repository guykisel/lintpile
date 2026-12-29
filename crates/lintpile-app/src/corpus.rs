use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::io::Write;

use anyhow::{bail, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::LintpileConfig;
use lintpile_engine::{Engine, RunOptions};
use lintpile_telemetry::SourceCoverage;
use lintpile_vcs::FsProvider;
use serde::{Deserialize, Serialize};

mod checkout;

#[derive(Debug, Deserialize)]
pub struct CorpusManifest {
    #[serde(default = "default_cache_dir")]
    pub cache_dir: String,
    #[serde(default)]
    pub targets: Vec<CorpusTarget>,
}

fn default_cache_dir() -> String {
    env::var("USERPROFILE")
        .or_else(|_| env::var("HOME"))
        .map_or_else(
            |_| ".lintpile-corpus".to_string(),
            |h| format!("{h}/.lintpile-corpus"),
        )
}

#[derive(Debug, Deserialize)]
pub struct CorpusTarget {
    pub name: String,
    /// Optional controls for pinned inputs, checked independently of policy.
    #[serde(default)]
    pub expect: Option<CorpusExpectations>,
    #[serde(flatten)]
    pub source: CorpusSource,
    /// If true, missing local directories are skipped cleanly instead of failing.
    #[serde(default)]
    pub optional: bool,
    /// Optional extra exclude globs for this target.
    #[serde(default)]
    pub exclude: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorpusExpectations {
    #[serde(default)]
    pub require_source: bool,
    pub files: usize,
    pub rules: BTreeMap<String, usize>,
}

impl CorpusExpectations {
    fn validate(
        &self,
        name: &str,
        metrics: &TargetMetrics,
        engine: &Engine,
        cfg: &LintpileConfig,
    ) -> Result<()> {
        if self.files == 0 || self.files != metrics.files_scanned {
            bail!("corpus {name}: expected {} files, scanned {} (check the pinned checkout and exclusions)", self.files, metrics.files_scanned);
        }
        let registered = engine.all_rules();
        for (rule, expected) in &self.rules {
            let metadata = registered
                .iter()
                .find(|r| r.id == *rule)
                .with_context(|| format!("corpus {name}: unregistered expected rule {rule}"))?;
            if cfg
                .effective_severity(rule, metadata.default_severity)
                .is_none()
            {
                bail!("corpus {name}: expected rule {rule} is disabled");
            }
            let actual = metrics
                .diagnostics_by_rule
                .get(rule)
                .copied()
                .unwrap_or_default();
            if actual != *expected {
                bail!("corpus {name}: expected {expected} findings for {rule}, observed {actual}");
            }
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum CorpusSource {
    Git {
        url: String,
        #[serde(default)]
        rev: Option<String>,
    },
    Local {
        path: String,
        #[serde(default)]
        env_var: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CorpusSnapshot {
    pub targets: BTreeMap<String, TargetMetrics>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetMetrics {
    /// Snapshots written before source coverage was recorded have unknown coverage.
    pub source_coverage: Option<SourceCoverage>,
    pub files_scanned: usize,
    pub total_duration_ms: u64,
    pub diagnostics_total: usize,
    pub diagnostics_by_severity: BTreeMap<String, usize>,
    pub diagnostics_by_rule: BTreeMap<String, usize>,
    pub fixable_files: usize,
    pub all_fixes_converged: bool,
}

pub fn run_corpus(
    workspace_root: &Utf8Path,
    manifest_path: &Utf8Path,
    only: &[String],
    snapshot_out: Option<&Utf8Path>,
    compare_path: Option<&Utf8Path>,
    engine: &Engine,
    base_config: &LintpileConfig,
) -> Result<()> {
    let raw = fs::read_to_string(manifest_path)
        .with_context(|| format!("failed to read corpus manifest `{manifest_path}`"))?;
    let manifest: CorpusManifest = toml::from_str(&raw)
        .with_context(|| format!("failed to parse corpus manifest `{manifest_path}`"))?;
    // Snapshot keys must be unique even when selection or optional inputs change.
    let mut names = BTreeSet::new();
    for target in &manifest.targets {
        if !names.insert(target.name.as_str()) {
            bail!("duplicate corpus target `{}`", target.name.escape_debug());
        }
    }
    for requested in only {
        if !names.contains(requested.as_str()) {
            let hint = crate::suggestion::hint(requested, names.iter().copied());
            bail!("unknown corpus target {requested}{hint}");
        }
    }

    let cache_dir = expand_env_vars(&manifest.cache_dir);
    let cache_path = Utf8PathBuf::from(cache_dir);

    let baseline_snap: Option<CorpusSnapshot> = match compare_path {
        Some(p) => {
            let s = fs::read_to_string(p)
                .with_context(|| format!("failed to read corpus baseline `{p}`"))?;
            Some(serde_json::from_str(&s)?)
        }
        None => None,
    };

    let mut results = BTreeMap::new();

    println!(
        "{:<18} {:>8} {:>8} {:>10} {:>8} {:>10}",
        "TARGET", "FILES", "TIME(ms)", "DIAGS", "FIXABLE", "CONVERGED"
    );
    println!("{}", "-".repeat(68));

    for target in &manifest.targets {
        if !only.is_empty() && !only.iter().any(|o| o == &target.name) {
            continue;
        }

        let Some(target_root) = resolve_target_root(workspace_root, &cache_path, target)? else {
            println!(
                "{:<18} (skipped — optional local target not found)",
                target.name
            );
            continue;
        };

        let mut cfg = base_config.clone();
        super::context::apply(&target_root, &mut cfg);
        cfg.workspace.exclude.extend(target.exclude.clone());

        let vcs = FsProvider::new(target_root.clone());
        let run = engine.run(
            &target_root,
            &cfg,
            &vcs,
            &RunOptions {
                apply_fixes: true,
                dry_run: true,
                ..RunOptions::default()
            },
        )?;

        let all_converged = run.fix_summaries.iter().all(|s| s.converged);
        let coverage = run.metrics.source_coverage;
        let tm = TargetMetrics {
            source_coverage: Some(coverage),
            files_scanned: run.metrics.files_scanned,
            total_duration_ms: run.metrics.total_duration_ms,
            diagnostics_total: run.metrics.diagnostics_total,
            diagnostics_by_severity: run.metrics.diagnostics_by_severity,
            diagnostics_by_rule: run.metrics.diagnostics_by_rule,
            fixable_files: run.fix_summaries.len(),
            all_fixes_converged: all_converged,
        };

        let delta_str = baseline_snap
            .as_ref()
            .and_then(|b| b.targets.get(&target.name))
            .map_or_else(String::new, |prev| {
                let d_diff = isize::try_from(tm.diagnostics_total).unwrap_or(0)
                    - isize::try_from(prev.diagnostics_total).unwrap_or(0);
                let previous = match prev.source_coverage {
                    None => " (previous source coverage unknown)",
                    Some(c) if c.incomplete() => " (previous source coverage incomplete)",
                    Some(_) => "",
                };
                format!(" (delta {d_diff:+}){previous}")
            });

        println!(
            "{:<18} {:>8} {:>8} {:>10} {:>8} {:>10}{}",
            target.name,
            tm.files_scanned,
            tm.total_duration_ms,
            tm.diagnostics_total,
            tm.fixable_files,
            if tm.all_fixes_converged { "yes" } else { "NO!" },
            delta_str
        );

        if coverage.incomplete() {
            let detail = lintpile_output::coverage_message(coverage);
            if target.expect.as_ref().is_some_and(|e| e.require_source) {
                bail!(
                    "corpus {}: incomplete source coverage. {detail}",
                    target.name
                );
            }
            println!("  incomplete source coverage. {detail}");
        }
        if let Some(expected) = &target.expect {
            expected.validate(&target.name, &tm, engine, &cfg)?;
        }
        results.insert(target.name.clone(), tm);
    }

    if let Some(out) = snapshot_out {
        let snap = CorpusSnapshot { targets: results };
        let mut bytes = serde_json::to_vec_pretty(&snap)?;
        bytes.push(b'\n');
        save_snapshot(out, &bytes)?;
        println!("Saved corpus snapshot to `{out}`");
    }

    Ok(())
}

// Even unselected targets may have hard links outside their trees. Require
// a fresh destination at open time rather than walking every target or
// assuming that replacing a directory entry protects the comparison input.
fn save_snapshot(out: &Utf8Path, bytes: &[u8]) -> Result<()> {
    // A new alternate stream is not a new file. Leave drive prefixes alone.
    #[cfg(windows)]
    if out
        .components()
        .any(|part| matches!(part, camino::Utf8Component::Normal(name) if name.contains(':')))
    {
        bail!("--snapshot requires a new file, not an alternate data stream: `{out}`");
    }
    if let Some(parent) = out.parent()
        && !parent.as_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create --snapshot directory `{parent}`"))?;
    }
    fs::File::create_new(out)
        .with_context(|| format!("cannot create --snapshot `{out}`; choose a new file separate from --compare, the manifest and source files"))?
        .write_all(bytes)
        .with_context(|| format!("cannot write --snapshot `{out}`"))
}

fn resolve_target_root(
    workspace_root: &Utf8Path,
    cache_dir: &Utf8Path,
    target: &CorpusTarget,
) -> Result<Option<Utf8PathBuf>> {
    match &target.source {
        CorpusSource::Local { path, env_var } => {
            let resolved_str = env_var
                .as_deref()
                .and_then(|v| env::var(v).ok())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| expand_env_vars(path));
            let p = Utf8PathBuf::from(resolved_str);
            let abs = if p.is_absolute() {
                p
            } else {
                workspace_root.join(p)
            };
            if abs.is_dir() {
                Ok(Some(abs))
            } else if target.optional {
                Ok(None)
            } else {
                bail!(
                    "corpus target `{}` directory not found: `{abs}`",
                    target.name
                )
            }
        }
        CorpusSource::Git { url, rev } => {
            let dest = checkout::prepare(cache_dir, &target.name, url, rev.as_deref())
                .with_context(|| format!("cannot prepare Git corpus target `{}`", target.name))?;
            Ok(Some(dest))
        }
    }
}

fn expand_env_vars(input: &str) -> String {
    let home = env::var("USERPROFILE")
        .or_else(|_| env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string());
    input.replace("${HOME}", &home).replace("$HOME", &home)
}
