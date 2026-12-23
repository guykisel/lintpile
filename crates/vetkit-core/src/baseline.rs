use std::collections::BTreeSet;
use std::fs;

use anyhow::{Context, Result};
use camino::Utf8Path;
use serde::{Deserialize, Serialize};

use crate::Diagnostic;

/// Snapshot of known diagnostic fingerprints so legacy repositories can gate CI on new issues only.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Baseline {
    pub version: u32,
    pub fingerprints: BTreeSet<String>,
}

impl Baseline {
    pub const CURRENT_VERSION: u32 = 1;

    pub fn from_diagnostics(diagnostics: &[Diagnostic]) -> Self {
        Self {
            version: Self::CURRENT_VERSION,
            fingerprints: diagnostics.iter().map(|d| d.fingerprint.clone()).collect(),
        }
    }

    pub fn load(path: &Utf8Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read baseline file `{path}`"))?;
        serde_json::from_str(&raw)
            .with_context(|| format!("failed to parse baseline file `{path}`"))
    }

    pub fn save(&self, path: &Utf8Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, format!("{json}\n"))
            .with_context(|| format!("failed to write baseline file `{path}`"))
    }

    pub fn contains(&self, fingerprint: &str) -> bool {
        self.fingerprints.contains(fingerprint)
    }
}
