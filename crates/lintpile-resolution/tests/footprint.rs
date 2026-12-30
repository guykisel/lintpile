use lintpile_core::Inventory::{Complete, Partial};
use lintpile_resolution::footprint::{groups, Footprint};
use std::collections::BTreeMap;

#[test]
fn missing_evidence_can_hide_both_a_bridge_and_a_match() {
    let mut known = Footprint::new(Complete);
    known.record("health", 7);
    let unknown = Footprint::new(Partial);
    assert_eq!(known.difference(&unknown), None);
    assert_eq!(unknown.difference(&known), None);
    let mut members = BTreeMap::from([("hurt", known), ("draw", Footprint::new(Complete))]);
    assert_eq!(groups(&members, Partial, |_| true), None);
    members.insert("update", unknown);
    assert_eq!(groups(&members, Complete, |_| true), None);
}

#[test]
fn all_four_by_three_footprints_agree_with_pairwise_reachability() {
    for bits in 0..4096 {
        let row = |i: usize| (bits >> (3 * i)) & 7;
        let members: BTreeMap<_, _> = (0..4)
            .rev()
            .map(|i| {
                let mut facts = Footprint::new(Complete);
                for k in 0..3 {
                    if row(i) & (1 << k) != 0 {
                        facts.record(k, ());
                    }
                }
                (i, facts)
            })
            .collect();
        let mut paths = [[false; 4]; 4];
        for (i, line) in paths.iter_mut().enumerate() {
            for (j, pair) in line.iter_mut().enumerate() {
                *pair = i == j || row(i) & row(j) != 0;
            }
        }
        for k in 0..4 {
            for i in 0..4 {
                for j in 0..4 {
                    paths[i][j] |= paths[i][k] && paths[k][j];
                }
            }
        }
        let expected: Vec<Vec<_>> = paths
            .iter()
            .enumerate()
            .filter(|(i, line)| !line[..*i].contains(&true))
            .map(|(_, line)| (0..4).filter(|&j| line[j]).collect())
            .collect();
        assert_eq!(
            groups(&members, Complete, |_| true).unwrap(),
            expected,
            "{bits}"
        );
    }
}
