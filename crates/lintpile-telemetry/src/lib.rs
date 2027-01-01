use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use camino::Utf8Path;
use lintpile_core::{Severity, TelemetryConfig};
use serde::{Deserialize, Serialize};
use tracing_chrome::{ChromeLayerBuilder, FlushGuard};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

/// Per-file timing entry surfaced in `--stats` and JSONL telemetry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileTiming {
    pub path: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Enforcement {
    #[default]
    Unevaluated,
    Pass,
    Block,
    Shadow,
}

/// File gaps count distinct paths, including graph companions. Inventory gaps count consumers.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct SourceCoverage {
    pub over_limit: usize,
    #[serde(default)]
    pub binary: usize,
    #[serde(default)]
    pub invalid_utf8: usize,
    /// Required graph sources deliberately not followed.
    #[serde(default)]
    pub symlink: usize,
    /// Workspace analyses missing required facts, independent of findings or file gaps.
    #[serde(default)]
    pub partial_inventories: usize,
    /// Distinct unresolved targets needed by selected checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved_targets: Option<std::num::NonZeroUsize>,
    pub max_text_read_bytes: u64,
}

impl SourceCoverage {
    pub fn incomplete(self) -> bool {
        self.over_limit != 0
            || self.binary != 0
            || self.invalid_utf8 != 0
            || self.symlink != 0
            || self.partial_inventories != 0
            || self.unresolved_targets.is_some()
    }
}

/// Initial findings after rule selection and severity overrides, counted with multiplicity.
/// Each eligible occurrence has exactly one outcome. Counts do not measure rule executions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuleOccurrences {
    pub eligible: usize,
    pub suppressed: usize,
    pub baselined: usize,
    pub emitted: usize,
}

/// Structured performance and findings metrics captured for each lintpile run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunMetrics {
    #[serde(default)]
    pub source_coverage: SourceCoverage,
    /// Local report detail only. Do not persist input paths to JSONL telemetry.
    #[serde(skip)]
    pub input_gaps: lintpile_core::InputGaps,
    #[serde(default)]
    pub enforcement: Enforcement,
    pub timestamp_unix_secs: u64,
    pub files_scanned: usize,
    pub files_skipped_binary: usize,
    pub files_skipped_large: usize,
    pub cache_hits: usize,
    pub cache_misses: usize,
    pub bytes_read: u64,
    pub diagnostics_total: usize,
    pub diagnostics_suppressed: usize,
    pub diagnostics_baselined: usize,
    pub diagnostics_by_severity: BTreeMap<String, usize>,
    pub diagnostics_by_rule: BTreeMap<String, usize>,
    /// Only rules with eligible occurrences. Older telemetry lacks this breakdown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_occurrences: Option<BTreeMap<String, RuleOccurrences>>,
    pub fixes_applied: usize,
    pub fix_passes_total: usize,
    pub total_duration_ms: u64,
    pub linter_durations_ms: BTreeMap<String, u64>,
    pub slowest_files: Vec<FileTiming>,
}

impl RunMetrics {
    pub fn new_now() -> Self {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self {
            timestamp_unix_secs: ts,
            rule_occurrences: Some(BTreeMap::new()),
            ..Self::default()
        }
    }

    pub fn record_suppressed(&mut self, rule_id: String, count: usize) {
        self.diagnostics_suppressed += count;
        if let Some(rules) = &mut self.rule_occurrences {
            let row = rules.entry(rule_id).or_default();
            row.eligible += count;
            row.suppressed += count;
        }
    }

    pub fn record_baselined(&mut self, rule_id: &str) {
        self.diagnostics_baselined += 1;
        if let Some(rules) = &mut self.rule_occurrences {
            let row = rules.entry(rule_id.to_owned()).or_default();
            row.eligible += 1;
            row.baselined += 1;
        }
    }

    pub fn record_diagnostic(&mut self, rule_id: &str, severity: Severity) {
        if let Some(rules) = &mut self.rule_occurrences {
            let row = rules.entry(rule_id.to_owned()).or_default();
            row.eligible += 1;
            row.emitted += 1;
        }
        *self
            .diagnostics_by_severity
            .entry(severity.as_str().to_string())
            .or_insert(0) += 1;
        *self
            .diagnostics_by_rule
            .entry(rule_id.to_string())
            .or_insert(0) += 1;
    }

    pub fn record_linter_duration(&mut self, linter: &str, duration: Duration) {
        let ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        *self
            .linter_durations_ms
            .entry(linter.to_string())
            .or_insert(0) += ms;
    }

    pub fn set_total_duration(&mut self, duration: Duration) {
        self.total_duration_ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
    }

    /// Appends this run's metrics as one JSON line to `path`.
    pub fn write_jsonl(&self, path: &Utf8Path) -> Result<()> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .with_context(|| format!("failed to open telemetry sink `{path}`"))?;
        let line = serde_json::to_string(self)?;
        writeln!(file, "{line}")?;
        Ok(())
    }

    /// Persists metrics if telemetry is enabled and a sink path is configured.
    pub fn flush_if_enabled(&self, cfg: &TelemetryConfig) -> Result<()> {
        if let Some(path) = cfg.enabled_sink() {
            self.write_jsonl(path)?;
        }
        Ok(())
    }
}

/// Guard that flushes any active Chrome/Perfetto performance trace on drop.
pub struct TelemetryGuard {
    _chrome_guard: Option<FlushGuard>,
}

/// Initializes structured tracing output and optional Chrome/Perfetto performance trace export.
///
/// An explicit trace requires a new file. Open the resulting Chrome trace
/// in `https://ui.perfetto.dev` or `chrome://tracing` to inspect worker spans.
/// The file is created before attempting
/// to install the global subscriber. Without a trace request, an embedding application
/// can keep its own subscriber.
pub fn init_tracing(verbose: bool, trace_perf_path: Option<&Utf8Path>) -> Result<TelemetryGuard> {
    let default_level = if trace_perf_path.is_some() {
        "info"
    } else if verbose {
        "debug"
    } else {
        "warn"
    };
    let filter = EnvFilter::try_from_env("LINTPILE_LOG")
        .or_else(|_| EnvFilter::try_from_env("RUST_LOG"))
        .unwrap_or_else(|_| EnvFilter::new(default_level));

    let fmt_layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_target(false);

    if let Some(path) = trace_perf_path {
        if let Some(parent) = path.parent()
            && !parent.as_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create parent directory for trace `{path}`"))?;
        }
        // ChromeLayerBuilder::file panics if the destination cannot be created.
        let file = std::fs::File::create_new(path).with_context(|| {
            format!("failed to create a new trace at `{path}`; choose an unused file name")
        })?;
        let (chrome_layer, guard) = ChromeLayerBuilder::new()
            .writer(file)
            .include_args(true)
            .build();
        tracing_subscriber::registry()
            .with(filter)
            .with(fmt_layer)
            .with(chrome_layer)
            .try_init()
            .with_context(|| format!("failed to initialize trace subscriber for `{path}`"))?;
        return Ok(TelemetryGuard {
            _chrome_guard: Some(guard),
        });
    }

    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(fmt_layer)
        .try_init();
    Ok(TelemetryGuard {
        _chrome_guard: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_occurrences_are_distinct_from_an_empty_check() -> Result<()> {
        let mut row = serde_json::to_value(RunMetrics::new_now())?;
        assert_eq!(row["rule_occurrences"], serde_json::json!({}));
        row.as_object_mut().unwrap().remove("rule_occurrences");
        let old: RunMetrics = serde_json::from_value(row.clone())?;
        assert!(old.rule_occurrences.is_none());
        assert_eq!(serde_json::to_value(old)?, row);
        Ok(())
    }
}
