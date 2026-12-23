use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use anyhow::{ensure, Context, Result};
use camino::Utf8Path;
use serde::{Deserialize, Serialize};

use crate::Diagnostic;

/// Snapshot of known diagnostic fingerprints so legacy repositories can gate CI on new issues only.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Baseline {
    pub version: u32,
    pub fingerprints: BTreeMap<String, usize>,
}

impl Baseline {
    pub const CURRENT_VERSION: u32 = 2;

    pub fn from_diagnostics(diagnostics: &[Diagnostic]) -> Self {
        let mut fingerprints = BTreeMap::new();
        for diag in diagnostics {
            *fingerprints.entry(diag.fingerprint.clone()).or_default() += 1;
        }
        Self {
            version: Self::CURRENT_VERSION,
            fingerprints,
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
                fingerprints: old.into_iter().map(|key| (key, 1)).collect(),
            });
        }
        ensure!(
            value["version"] == Self::CURRENT_VERSION,
            "unsupported baseline version in {path}"
        );
        Ok(serde_json::from_value(value)?)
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
        let mut seen = BTreeMap::new();
        diagnostics.retain(|diag| {
            let Some((key, limit)) = self.fingerprints.get_key_value(&diag.fingerprint) else {
                return true;
            };
            let count = seen.entry(key).or_insert(0);
            *count += 1;
            *count > *limit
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
