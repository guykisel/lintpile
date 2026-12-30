//! A recorded check can be scoped. Only a confirmed, comparable full pair
//! can authorize a reduction. Neither writer accepts detached counts or evidence.
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;

use anyhow::{ensure, Context, Result};
use camino::Utf8Path;
use lintpile_core::{baseline::Provenance, Baseline};
use lintpile_engine::RunResult;

pub(super) struct Snapshot<'a>(&'a Baseline);

impl<'a> TryFrom<&'a RunResult> for Snapshot<'a> {
    type Error = anyhow::Error;

    fn try_from(result: &'a RunResult) -> Result<Self> {
        let coverage = result.metrics.source_coverage;
        ensure!(
            !coverage.incomplete(),
            "refusing to write baseline with incomplete source coverage. {}",
            lintpile_output::coverage_message(coverage)
        );
        result
            .recorded_baseline()
            .map(Self)
            .context("cannot write baseline without recorded scan provenance")
    }
}

impl Snapshot<'_> {
    pub(super) fn save(&self, path: &Utf8Path) -> Result<()> {
        self.0.save(path)
    }

    pub(super) fn fingerprint_count(&self) -> usize {
        self.0.fingerprints.len()
    }
}

pub(super) type Counts = BTreeMap<String, usize>;

fn excess(left: &Counts, right: &Counts) -> Counts {
    left.iter()
        .filter_map(|(key, count)| {
            let extra = count.saturating_sub(right.get(key).copied().unwrap_or(0));
            (extra > 0).then(|| (key.clone(), extra))
        })
        .collect()
}

pub(super) struct Changes {
    pub(super) introduced: Counts,
    pub(super) missing: Counts,
    pub(super) persistent: Counts,
}

pub(super) enum Comparison {
    Preview(Changes),
    Verified(Reduction),
}

pub(super) struct Reduction {
    changes: Changes,
    provenance: Provenance,
}

impl Changes {
    fn between(old: &Counts, new: &Counts) -> Self {
        let missing = excess(old, new);
        Self {
            introduced: excess(new, old),
            persistent: excess(old, &missing),
            missing,
        }
    }
}

impl Comparison {
    pub(super) fn new(previous: &Baseline, current: &Baseline, confirmed: bool) -> Result<Self> {
        let changes = || Changes::between(&previous.fingerprints, &current.fingerprints);
        if !confirmed {
            return Ok(Self::Preview(changes()));
        }
        previous.verify_reduction(current)?;
        let provenance = current
            .provenance
            .as_ref()
            .context("missing scan provenance")?;
        Ok(Self::Verified(Reduction {
            changes: changes(),
            provenance: provenance.clone(),
        }))
    }
}

impl Reduction {
    pub(super) fn changes(&self) -> &Changes {
        &self.changes
    }

    pub(super) fn save_new(&self, path: &Utf8Path) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(&serde_json::json!({
            "version": Baseline::CURRENT_VERSION,
            "fingerprints": self.changes.persistent,
            "provenance": self.provenance,
        }))?;
        bytes.push(b'\n');
        File::create_new(path)
            .with_context(|| format!("cannot create new baseline at {path}"))?
            .write_all(&bytes)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lintpile_core::baseline::ScanScope;

    #[test]
    fn reduction_owns_only_the_verified_pairs_counts_and_evidence() -> Result<()> {
        let digest = "a".repeat(64);
        let old = Baseline {
            version: Baseline::CURRENT_VERSION,
            fingerprints: Counts::from([("approved".into(), 2)]),
            provenance: Some(Provenance {
                scope: ScanScope::Workspace,
                configuration: digest.clone(),
                targets: digest.clone(),
                rules: digest.clone(),
                inventory: digest.clone(),
                filters: digest,
            }),
        };
        let mut current = old.clone();
        current.fingerprints.insert("introduced".into(), 1);
        assert!(matches!(
            Comparison::new(&old, &current, false)?,
            Comparison::Preview(_)
        ));
        let Comparison::Verified(reduction) = Comparison::new(&old, &current, true)? else {
            anyhow::bail!("matching full scans should permit a reduction");
        };
        current.fingerprints.clear();
        current.provenance.as_mut().unwrap().inventory = "b".repeat(64);
        assert!(Comparison::new(&old, &current, true).is_err());
        assert_eq!(reduction.changes().persistent, old.fingerprints);
        assert_eq!(reduction.provenance.inventory, "a".repeat(64));
        Ok(())
    }
}
