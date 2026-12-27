use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::process::Command;

use anyhow::{bail, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::LintpileConfig;
use lintpile_engine::{Engine, RunOptions};
use lintpile_vcs::FsProvider;
use serde::{Deserialize, Serialize};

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
        let tm = TargetMetrics {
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
                format!(" (delta {d_diff:+})")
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

        if let Some(expected) = &target.expect {
            expected.validate(&target.name, &tm, engine, &cfg)?;
        }
        results.insert(target.name.clone(), tm);
    }

    if let Some(out) = snapshot_out {
        if let Some(parent) = out.parent()
            && !parent.as_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let snap = CorpusSnapshot { targets: results };
        fs::write(out, format!("{}\n", serde_json::to_string_pretty(&snap)?))?;
        println!("Saved corpus snapshot to `{out}`");
    }

    Ok(())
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
            fs::create_dir_all(cache_dir)?;
            let dest = cache_dir.join(&target.name);
            if !dest.exists() {
                let mut cmd = Command::new("git");
                cmd.args(["clone", "--depth", "1", url.as_str(), dest.as_str()]);
                let status = cmd
                    .status()
                    .with_context(|| format!("failed to clone corpus repo `{url}`"))?;
                if !status.success() {
                    bail!(
                        "`git clone {url}` failed for corpus target `{}`",
                        target.name
                    );
                }
            }
            if let Some(target_rev) = rev {
                let fetch = Command::new("git")
                    .current_dir(dest.as_std_path())
                    .args(["fetch", "--depth", "1", "origin", target_rev.as_str()])
                    .status()
                    .with_context(|| format!("failed to fetch `{target_rev}`"))?;
                let checkout_target = if fetch.success() {
                    "FETCH_HEAD"
                } else {
                    target_rev.as_str()
                };
                let status = Command::new("git")
                    .current_dir(dest.as_std_path())
                    .args(["checkout", "--quiet", checkout_target])
                    .status()
                    .with_context(|| format!("failed to checkout `{target_rev}`"))?;
                if !status.success() {
                    bail!(
                        "failed to checkout `{target_rev}` for corpus target `{}`",
                        target.name
                    );
                }
            }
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
