use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use anyhow::{ensure, Context, Result};
use camino::Utf8Path;
use serde::{Deserialize, Serialize};

use crate::Diagnostic;

/// Snapshot evidence for reviewing a reduction. Digests avoid exporting local paths or policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    pub scope: ScanScope,
    pub configuration: String,
    pub targets: String,
    pub rules: String,
    pub inventory: String,
    pub filters: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanScope {
    Workspace,
    Paths,
    Changes,
}

/// Snapshot of known diagnostic fingerprints so legacy repositories can gate CI on new issues only.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Baseline {
    pub version: u32,
    pub fingerprints: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
}

impl Baseline {
    const OCCURRENCE_COUNTS: u32 = 2;
    pub const CURRENT_VERSION: u32 = 3;

    pub fn from_diagnostics(diagnostics: &[Diagnostic]) -> Self {
        let mut fingerprints = BTreeMap::new();
        for diag in diagnostics {
            *fingerprints.entry(diag.fingerprint.clone()).or_default() += 1;
        }
        Self {
            version: Self::CURRENT_VERSION,
            fingerprints,
            provenance: None,
        }
    }

    pub fn load(path: &Utf8Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read baseline file `{path}`"))?;
        let value: serde_json::Value = serde_json::from_str(&raw)
            .with_context(|| format!("failed to parse baseline file `{path}`"))?;
        if value["version"] == 1 {
            let old: BTreeSet<String> = serde_json::from_value(value["fingerprints"].clone())?;
            return Ok(Self {
                version: Self::CURRENT_VERSION,
                provenance: None,
                fingerprints: old.into_iter().map(|key| (key, 1)).collect(),
            });
        }
        ensure!(
            value["version"] == Self::OCCURRENCE_COUNTS
                || value["version"] == Self::CURRENT_VERSION,
            "unsupported baseline version in {path}"
        );
        let mut baseline: Self = serde_json::from_value(value)?;
        if baseline.version == Self::OCCURRENCE_COUNTS {
            baseline.provenance = None;
        }
        Ok(baseline)
    }

    /// Do not promote unseen findings to resolved without comparable scan evidence.
    pub fn verify_reduction(&self, current: &Self) -> Result<()> {
        let (Some(old), Some(new)) = (&self.provenance, &current.provenance) else {
            anyhow::bail!(
                "missing scan provenance; regenerate both baselines from reviewed full scans"
            );
        };
        ensure!(
            old.scope == ScanScope::Workspace && new.scope == ScanScope::Workspace,
            "baseline reductions require two full workspace scans"
        );
        for (name, before, after) in [
            ("targets", &old.targets, &new.targets),
            ("rules", &old.rules, &new.rules),
            ("filters", &old.filters, &new.filters),
            ("configuration", &old.configuration, &new.configuration),
            ("file inventory", &old.inventory, &new.inventory),
        ] {
            ensure!(
                before == after && blake3::Hash::from_hex(before).is_ok(),
                "incompatible baseline {name}; review the scans before reducing allowances"
            );
        }
        Ok(())
    }

    pub fn save(&self, path: &Utf8Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, format!("{json}\n"))
            .with_context(|| format!("failed to write baseline file `{path}`"))
    }

    pub fn contains(&self, fingerprint: &str) -> bool {
        self.fingerprints
            .get(fingerprint)
            .is_some_and(|count| *count > 0)
    }

    /// Consume at most the recorded number of occurrences in diagnostic order.
    pub fn filter(&self, diagnostics: &mut Vec<Diagnostic>) {
        self.filter_with(diagnostics, |_| {});
    }

    /// Observe each occurrence removed by the baseline, not just distinct fingerprints.
    pub fn filter_with(
        &self,
        diagnostics: &mut Vec<Diagnostic>,
        mut on_match: impl FnMut(&Diagnostic),
    ) {
        let mut seen = BTreeMap::new();
        diagnostics.retain(|diag| {
            let Some((key, limit)) = self.fingerprints.get_key_value(&diag.fingerprint) else {
                return true;
            };
            let count = seen.entry(key).or_insert(0);
            *count += 1;
            let keep = *count > *limit;
            if !keep {
                on_match(diag);
            }
            keep
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Location, Severity};

    #[test]
    fn filter_preserves_excess_occurrences() {
        let diag = Diagnostic::new(
            "test/duplicate",
            "test",
            Severity::Error,
            "same",
            Location::file("file.rs"),
        );
        let base = Baseline::from_diagnostics(&[diag.clone(), diag.clone()]);
        assert!(base.contains(&diag.fingerprint));
        assert!(!base.contains("new"));
        for total in 0usize..=5 {
            let mut findings = vec![diag.clone(); total];
            base.filter(&mut findings);
            assert_eq!(findings.len(), total.saturating_sub(2));
        }
    }
}
