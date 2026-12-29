use std::collections::BTreeMap;

use lintpile_core::coverage::{
    compare, Coverage,
    Coverage::{Covered, Missing, Unknown},
};
use lintpile_core::Inventory::{Complete, Partial};

#[test]
fn every_legal_case_needs_its_own_route() {
    // A callback or relay works, but a local callback cannot cover a remote save.
    let cases = BTreeMap::from([
        ("worker", [Missing("disabled"), Missing("no relay")]),
        ("director", [Covered("direct"), Unknown]),
        ("unknown base", [Unknown, Missing("no relay")]),
        ("worker2", [Missing("disabled"), Covered("message")]),
    ]);
    let result = compare(&cases, Complete, |&[a, b]| a.or(b));
    assert_eq!(result.missing, Some((&"worker", "disabled")));
    assert_eq!(result.covered, Some((&"director", "direct")));
    assert_eq!(result.unknown, Some(&"unknown base"));
    assert_eq!(result.inventory, Partial);
    assert!(!result.all_covered());
}

#[test]
fn absence_of_a_counterexample_requires_a_nonempty_closed_domain() {
    let mut cases = BTreeMap::new();
    let resolve = |row: &Coverage<u8>| *row;
    assert!(!compare(&cases, Complete, resolve).all_covered());
    cases.insert(2, Covered(22));
    assert!(compare(&cases, Complete, resolve).all_covered());
    assert!(!compare(&cases, Partial, resolve).all_covered());
    cases.insert(1, Covered(11));
    cases.insert(4, Missing(()));
    cases.insert(3, Missing(()));
    for inventory in [Complete, Partial] {
        let result = compare(&cases, inventory, resolve);
        assert_eq!(result.covered, Some((&1, 11)));
        assert_eq!(result.missing, Some((&3, ())));
        assert_eq!(result.inventory, inventory);
        assert!(!result.all_covered());
    }
}

fn completions(
    constructors: &[bool],
    flags: &[bool],
    transfers: &[bool],
) -> Coverage<(u8, u8), u8> {
    let mut possible = std::collections::BTreeSet::new();
    for &active in constructors {
        for &opt_in in flags {
            for &remote in transfers {
                possible.insert((active && opt_in) || remote);
            }
        }
    }
    if possible.len() == 2 {
        Unknown
    } else if possible.contains(&true) {
        Covered((1, 1))
    } else {
        Missing(2)
    }
}

#[test]
fn callback_or_relay_agrees_with_all_boolean_completions() {
    let states = [
        (Covered(1), &[true][..]),
        (Missing(2), &[false]),
        (Unknown, &[true, false]),
    ];
    for (constructed, constructors) in states {
        for (enabled, flags) in states {
            for (relay, transfers) in states {
                let actual = constructed.and(enabled).or(relay.and(Covered(1)));
                assert_eq!(actual, completions(constructors, flags, transfers));
            }
        }
    }
    let connected = Covered::<_, ()>("worker").and(Covered(7));
    assert_eq!(connected.or(Covered(("relay", 8))), Covered(("worker", 7)));
    assert_eq!(Missing::<(), _>(1).or(Missing(2)), Missing(1));
}
