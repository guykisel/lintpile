use std::collections::BTreeMap;
use std::fs;

use anyhow::{Context, Result};
use camino::Utf8Path;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
struct ChromeEvent {
    #[serde(default)]
    name: String,
    #[serde(default)]
    ph: String,
    #[serde(default)]
    dur: Option<f64>,
    #[serde(default)]
    ts: Option<f64>,
    #[serde(default)]
    tid: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpanSummary {
    pub name: String,
    pub count: usize,
    pub total_ms: f64,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TraceSummaryReport {
    pub trace_file: String,
    pub total_events: usize,
    pub spans: Vec<SpanSummary>,
}

/// Parses a `tracing-chrome` / Perfetto JSON trace file and aggregates per-span duration stats
/// so agents and humans can identify performance bottlenecks without opening a GUI.
pub fn summarize_trace(path: &Utf8Path) -> Result<TraceSummaryReport> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read Perfetto trace `{path}`"))?;
    let events: Vec<ChromeEvent> = serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse Chrome trace JSON `{path}`"))?;

    let mut durations_us: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    // Track open `B` (begin) events per (tid, name) to pair with `E` (end) events
    let mut open_stack: BTreeMap<(String, String), Vec<f64>> = BTreeMap::new();

    for ev in &events {
        if ev.name.is_empty() {
            continue;
        }
        match ev.ph.as_str() {
            "X" => {
                if let Some(d) = ev.dur {
                    durations_us.entry(ev.name.clone()).or_default().push(d);
                }
            }
            "B" => {
                if let Some(ts) = ev.ts {
                    let tid = ev
                        .tid
                        .as_ref()
                        .map_or_else(|| "0".to_string(), ToString::to_string);
                    open_stack
                        .entry((tid, ev.name.clone()))
                        .or_default()
                        .push(ts);
                }
            }
            "E" => {
                if let Some(ts) = ev.ts {
                    let tid = ev
                        .tid
                        .as_ref()
                        .map_or_else(|| "0".to_string(), ToString::to_string);
                    if let Some(start) = open_stack
                        .get_mut(&(tid, ev.name.clone()))
                        .and_then(Vec::pop)
                    {
                        let d = (ts - start).max(0.0);
                        durations_us.entry(ev.name.clone()).or_default().push(d);
                    }
                }
            }
            _ => {}
        }
    }

    let mut spans = Vec::with_capacity(durations_us.len());
    for (name, mut vals) in durations_us {
        if vals.is_empty() {
            continue;
        }
        vals.sort_by(f64::total_cmp);
        let count = vals.len();
        let total_us: f64 = vals.iter().sum();
        #[allow(clippy::cast_precision_loss)]
        let avg_us = total_us / (count as f64);
        let max_us = vals.last().copied().unwrap_or(0.0);
        let p95_idx = ((count - 1) * 95) / 100;
        let p95_us = vals[p95_idx];

        spans.push(SpanSummary {
            name,
            count,
            total_ms: round3(total_us / 1000.0),
            avg_ms: round3(avg_us / 1000.0),
            p95_ms: round3(p95_us / 1000.0),
            max_ms: round3(max_us / 1000.0),
        });
    }

    spans.sort_by(|a, b| b.total_ms.total_cmp(&a.total_ms));

    Ok(TraceSummaryReport {
        trace_file: path.to_string(),
        total_events: events.len(),
        spans,
    })
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}
