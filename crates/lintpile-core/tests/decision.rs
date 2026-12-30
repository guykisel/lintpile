use lintpile_core::{
    coverage::Coverage::{Covered, Missing, Unknown},
    distinctions::{analyze, preserves, Collision},
    Inventory::{Complete, Partial},
};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn fixed_observation_agrees_with_pair_search() {
    // Each of four cases has one binary observation and one binary answer.
    let ids = BTreeSet::from([0, 1, 2, 3]);
    for bits in 0..256 {
        let view = |i: usize| (bits >> (2 * i)) & 1;
        let answer = |i: usize| (bits >> (2 * i + 1)) & 1;
        let cases = ids.iter().map(|&i| (i, (view(i), answer(i)))).collect();
        let report = analyze(
            &ids,
            Complete,
            &BTreeSet::from([()]),
            |i, ()| view(i),
            |(a, b)| {
                if answer(a) == answer(b) {
                    Covered(())
                } else {
                    Missing(())
                }
            },
        )
        .unwrap();
        let lost = report.conflicts.values().any(|c| c.differing.is_empty());
        let result = preserves(&cases, Complete, |&row| Some(row));
        assert_ne!(result, Unknown);
        assert_eq!(matches!(result, Missing(_)), lost, "{bits}");
    }
}

#[test]
fn gaps_block_approval_but_not_an_independent_witness() {
    let mut cases = BTreeMap::new();
    assert_eq!(preserves(&cases, Complete, |&row| row), Unknown);
    cases.insert(3, Some(("x", false)));
    assert_eq!(preserves(&cases, Partial, |&row| row), Unknown);
    cases.insert(0, None);
    cases.insert(2, Some(("x", false)));
    assert_eq!(preserves(&cases, Complete, |&row| row), Unknown);
    cases.insert(4, Some(("x", true)));
    assert_eq!(
        preserves(&cases, Partial, |&row| row),
        Missing(Collision {
            observation: "x",
            first: (&2, false),
            second: (&4, true),
        })
    );
}

#[test]
fn late_conflict_can_borrow_the_observation() {
    let mut cases: BTreeMap<_, _> = (0..64).map(|n| (n, (n.to_string(), n))).collect();
    cases.insert(64, ("0".to_owned(), 64));
    assert_eq!(
        preserves(&cases, Complete, |(s, n)| Some((s.as_str(), *n))),
        Missing(Collision {
            observation: "0",
            first: (&0, 0),
            second: (&64, 64)
        })
    );
}
