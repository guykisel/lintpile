//! Reduce a reviewed, finite matrix. No execution of mined source code.
use anyhow::{ensure, Result};
use lintpile_core::{
    coverage::Coverage,
    distinctions::{analyze, Report},
    Inventory,
};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Matrix {
    consumers: Vec<String>,
    cases: Vec<(String, Vec<Option<bool>>)>,
}

impl Matrix {
    fn compare(&self) -> Result<Report<&str, &str, &str>> {
        let columns: BTreeSet<_> = self.consumers.iter().map(String::as_str).collect();
        let rows: BTreeSet<_> = self.cases.iter().map(|(s, _)| s.as_str()).collect();
        ensure!(
            columns.len() >= 2 && columns.len() == self.consumers.len(),
            "need unique consumers"
        );
        ensure!(
            !rows.is_empty() && rows.len() == self.cases.len(),
            "need unique cases"
        );
        ensure!(
            columns.len() <= 16 && rows.len() <= 12,
            "maximum 16 consumers and 12 cases"
        );
        let mut table = std::collections::BTreeMap::new();
        for (name, values) in &self.cases {
            ensure!(
                values.len() == columns.len(),
                "wrong number of outcomes for {name:?}"
            );
            for (consumer, &value) in self.consumers.iter().zip(values) {
                table.insert((consumer.as_str(), name.as_str()), value);
            }
        }
        // Unknown is not another outcome. Never select a separating suite
        // from an incomplete table, even if every pair has a known witness.
        let inventory = if table.values().any(Option::is_none) {
            Inventory::Partial
        } else {
            Inventory::Complete
        };
        let differs = |a, b, input| {
            matches!((table[&(a,input)],table[&(b,input)]),
            (Some(x), Some(y)) if x != y)
        };
        analyze(
            &columns,
            inventory,
            &rows,
            |consumer, input| table[&(consumer, input)],
            |(a, b)| {
                rows.iter()
                    .copied()
                    .find(|&input| differs(a, b, input))
                    .map_or(Coverage::Covered(()), Coverage::Missing)
            },
        )
        .map(|mut report| {
            // `analyze` compares exact fields; remove unequal missingness.
            for (&(a, b), conflict) in &mut report.conflicts {
                conflict.differing.retain(|&input| differs(a, b, input));
            }
            report
        })
        .ok_or_else(|| anyhow::anyhow!("unsupported matrix"))
    }
}

#[cfg(not(test))]
fn main() -> Result<()> {
    let matrix: Matrix = serde_json::from_reader(std::io::stdin().lock())?;
    let report = matrix.compare()?;
    println!(
        "Observed differences on supplied cases only: {:?}",
        report.conflicts
    );
    println!(
        "Inclusion-minimal distinguishing suites: {:?}",
        report.alternatives
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lintpile_core::distinctions::Alternatives;

    #[test]
    fn missingness_cannot_separate_consumers() {
        let mut matrix = Matrix {
            consumers: vec!["cook".into(), "saved".into(), "covered".into()],
            cases: vec![
                ("/Game/A".into(), vec![Some(true); 3]),
                (
                    "/Game/A+B".into(),
                    vec![Some(false), Some(true), Some(true)],
                ),
                (
                    "/Game/A.B".into(),
                    vec![Some(false), Some(false), Some(true)],
                ),
            ],
        };
        let suite = ["/Game/A+B", "/Game/A.B"].into();
        assert_eq!(
            matrix.compare().unwrap().alternatives,
            Alternatives::Complete([suite].into())
        );
        matrix.cases[2].1[2] = None;
        let partial = matrix.compare().unwrap();
        assert_eq!(partial.alternatives, Alternatives::Incomplete);
        assert_eq!(partial.conflicts.len(), 2);
        assert_eq!(
            partial.conflicts[&("cook", "covered")].differing,
            ["/Game/A+B"].into()
        );
        matrix.cases[2].1.pop();
        assert!(matrix.compare().is_err());
    }
}
