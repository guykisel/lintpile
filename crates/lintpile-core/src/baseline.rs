use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;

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
    #[serde(deserialize_with = "unique_counts")]
    pub fingerprints: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
}

// serde's derived structs reject repeated fields. Map keys need the same
// protection before a later count can replace an earlier allowance.
fn unique_counts<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, usize>, D::Error> {
    struct Counts;

    impl<'de> serde::de::Visitor<'de> for Counts {
        type Value = BTreeMap<String, usize>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object of unique fingerprint counts")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut counts = BTreeMap::new();
            while let Some((key, count)) = map.next_entry()? {
                if counts.insert(key, count).is_some() {
                    return Err(serde::de::Error::custom("duplicate baseline fingerprint"));
                }
            }
            Ok(counts)
        }
    }

    deserializer.deserialize_map(Counts)
}

// A sibling approval need not be named anywhere in this invocation. Inspect
// the same handle we truncate, preserving permissions and attached streams.
fn write_snapshot(path: &Utf8Path, bytes: &[u8]) -> Result<()> {
    let mut file = match fs::File::create_new(path) {
        Ok(new) => new,
        // On platforms without a link count only fresh files are safe.
        #[cfg(any(unix, windows))]
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            ensure!(
                fs::symlink_metadata(path)?.is_file(),
                "expected a regular baseline file, not a symbolic link or special file"
            );
            let existing = fs::OpenOptions::new().write(true).open(path)?;
            #[cfg(unix)]
            let links = std::os::unix::fs::MetadataExt::nlink(&existing.metadata()?);
            #[cfg(windows)]
            let links = winapi_util::file::information(&existing)?.number_of_links();
            ensure!(
                links == 1,
                "expected a single hard link for this baseline; choose a fresh destination"
            );
            existing.set_len(0)?;
            existing
        }
        Err(error) => return Err(error.into()),
    };
    file.write_all(bytes)?;
    Ok(())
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
        Self::parse(&raw).with_context(|| format!("failed to parse baseline file `{path}`"))
    }

    fn parse(raw: &str) -> Result<Self> {
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }

        #[derive(Deserialize)]
        struct Legacy {
            fingerprints: BTreeSet<String>,
        }

        // Dispatch on the version without materializing a JSON Value: that
        // would silently collapse duplicate keys before validation.
        match serde_json::from_str::<Version>(raw)?.version {
            1 => {
                let old = serde_json::from_str::<Legacy>(raw)?;
                return Ok(Self {
                    version: Self::CURRENT_VERSION,
                    provenance: None,
                    fingerprints: old.fingerprints.into_iter().map(|key| (key, 1)).collect(),
                });
            }
            Self::OCCURRENCE_COUNTS | Self::CURRENT_VERSION => {}
            _ => anyhow::bail!("unsupported baseline version"),
        }
        let mut baseline: Self = serde_json::from_str(raw)?;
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
            (
                "file inventory (selected paths or rule exclusions)",
                &old.inventory,
                &new.inventory,
            ),
        ] {
            ensure!(
                before == after && blake3::Hash::from_hex(before).is_ok(),
                "incompatible baseline {name}; review the scans before reducing allowances"
            );
        }
        Ok(())
    }

    pub fn save(&self, path: &Utf8Path) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(self)?;
        bytes.push(b'\n');
        write_snapshot(path, &bytes)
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
    fn baseline_keys_are_unique_after_json_decoding() {
        for version in [2, 3] {
            for counts in [r#""a":1,"a":2"#, r#""a":2,"\u0061":1"#, r#""a":1,"a":1"#] {
                let text = format!(r#"{{"version":{version},"fingerprints":{{{counts}}}}}"#);
                let error = Baseline::parse(&text).unwrap_err().to_string();
                assert!(error.contains("duplicate baseline fingerprint"), "{error}");
            }
            let text = format!(r#"{{"fingerprints":{{"a":1,"A":2}},"version":{version}}}"#);
            let baseline = Baseline::parse(&text).unwrap();
            assert_eq!(baseline.fingerprints["a"], 1);
            assert_eq!(baseline.fingerprints["A"], 2);
        }
        let legacy = Baseline::parse(r#"{"version":1,"fingerprints":["a","a"]}"#).unwrap();
        assert_eq!(legacy.fingerprints["a"], 1);
        let error = Baseline::parse(r#"{"version":2,"fingerprints":["x"]}"#).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("object of unique fingerprint counts"),
            "{error}"
        );
        for invalid in [
            r#"{"version":1,"fingerprints":[],"fingerprints":["x"]}"#,
            r#"{"version":3,"version":1,"fingerprints":[]}"#,
            r#"{"version":4,"fingerprints":{}}"#,
            r#"{"version":1,"fingerprints":{"x":1}}"#,
        ] {
            assert!(Baseline::parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn only_current_snapshots_can_carry_reduction_evidence() {
        let current = r#"{"version":3,"fingerprints":{},"provenance":{
            "scope":"workspace","configuration":"a","targets":"b",
            "rules":"c","inventory":"d","filters":"e"}}"#;
        assert!(Baseline::parse(current).unwrap().provenance.is_some());
        let previous = current.replace('3', "2");
        assert!(Baseline::parse(&previous).unwrap().provenance.is_none());
    }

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
