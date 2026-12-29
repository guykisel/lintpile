use lintpile_core::{
    common_actions::{common, Case, Conflict},
    coverage::Coverage::{Covered, Missing, Unknown},
    Inventory::{Complete, Partial},
    Span,
};
use std::collections::BTreeSet;

#[path = "../examples/common_actions.rs"]
mod example;
use example::Response::{Chance, Guaranteed};

#[test]
fn cue_boundary_and_source_backed_minimal_conflict() {
    example::main().unwrap();
    let moves = BTreeSet::from(["left", "right", "jump"]);
    assert!(example::attacks(Chance).unwrap().is_none());
    assert!(example::attacks(Guaranteed { signal_ms: None }).is_err());
    let early = example::attacks(Guaranteed {
        signal_ms: Some(500),
    })
    .unwrap()
    .unwrap();
    let report = common(Some(&moves), &early, Complete).unwrap();
    assert_eq!(
        report[&("swing", false)],
        Covered(BTreeSet::from([&"left"]))
    );
    assert_eq!(
        report[&("swing", true)],
        Covered(BTreeSet::from([&"right", &"jump"]))
    );
    let mut late = example::attacks(Guaranteed {
        signal_ms: Some(501),
    })
    .unwrap()
    .unwrap();
    let mut dodge = example::attacks(Guaranteed {
        signal_ms: Some(501),
    })
    .unwrap()
    .unwrap();
    for row in &mut dodge {
        row.allowed.insert("dodge");
    }
    let expanded = BTreeSet::from(["left", "right", "jump", "dodge"]);
    assert_eq!(
        common(Some(&expanded), &dodge, Complete).unwrap()[&("swing", false)],
        Covered(BTreeSet::from([&"dodge"]))
    );
    late.push(Case {
        history: late[0].history,
        allowed: late[0].allowed.clone(),
        evidence: Span::new(100, 116),
    });
    for inventory in [Complete, Partial] {
        let report = common(Some(&moves), &late, inventory).unwrap();
        let Missing(Conflict::Incompatible { excluded_by }) = &report[&("swing", false)] else {
            panic!()
        };
        assert_eq!(excluded_by.len(), 3);
        assert_eq!(*excluded_by[&"jump"], Span::new(0, 16));
        assert_eq!(*excluded_by[&"right"], Span::new(17, 32));
        assert_eq!(*excluded_by[&"left"], Span::new(33, 49));
    }
}

#[test]
fn target_dependent_orders_need_permission_to_branch() {
    let actions = BTreeSet::from(example::ORDERS);
    let fixed = example::releases(|_| ());
    assert_eq!(fixed[0].allowed, BTreeSet::from(["BAC", "BCA", "CBA"]));
    assert_eq!(fixed[1].allowed, BTreeSet::from(["ACB", "CAB", "CBA"]));
    assert_eq!(fixed[2].allowed, BTreeSet::from(["ABC", "ACB", "BAC"]));
    let report = common(Some(&actions), &fixed, Complete).unwrap();
    let Missing(Conflict::Incompatible { excluded_by }) = &report[&()] else {
        panic!()
    };
    assert_eq!(excluded_by.len(), 6);
    for (order, &&(pack, dependency)) in excluded_by {
        assert!(order.find(pack).unwrap() < order.find(dependency).unwrap());
    }
    let known = example::releases(|c| c);
    assert!(common(Some(&actions), &known, Complete)
        .unwrap()
        .values()
        .all(|r| matches!(r, Covered(_))));
    let bit = example::releases(|c| c == 'C');
    let plan = common(Some(&actions), &bit, Complete).unwrap();
    assert_eq!(plan[&false], Covered(BTreeSet::from([&"CBA"])));
    assert!(matches!(&plan[&true],Covered(orders) if orders.contains(&"ABC")));
}

#[test]
fn dead_end_and_incomplete_inputs_are_different() {
    let moves = BTreeSet::from([0, 1, 2]);
    let rows = [
        Case {
            history: 0,
            allowed: BTreeSet::from([0, 1]),
            evidence: 0,
        },
        Case {
            history: 0,
            allowed: BTreeSet::from([1, 2]),
            evidence: 1,
        },
        Case {
            history: 0,
            allowed: BTreeSet::new(),
            evidence: 2,
        },
    ];
    assert_eq!(
        common(Some(&moves), &rows, Complete).unwrap()[&0],
        Missing(Conflict::NoMove(&2))
    );
    assert_eq!(
        common(Some(&moves), &rows[..2], Partial).unwrap()[&0],
        Unknown
    );
    assert_eq!(
        common(Some(&moves), &rows[..2], Complete).unwrap()[&0],
        Covered(BTreeSet::from([&1]))
    );
    assert!(common(None, &rows, Complete).is_none());
    assert!(common(Some(&moves), &rows[..0], Complete).is_none());
    assert!(common(Some(&BTreeSet::from([0, 1])), &rows, Complete).is_none());
}

#[test]
fn compare_every_three_move_table_to_all_observation_policies() {
    let moves = BTreeSet::from([0, 1, 2]);
    let mut solvable = 0;
    let mut triples = 0;
    for histories in [[0, 0, 0], [0, 0, 1], [0, 1, 0], [0, 1, 1], [0, 1, 2]] {
        for table in 0..343usize {
            let masks = [1 + table % 7, 1 + table / 7 % 7, 1 + table / 49];
            let accepts = |i: usize, a: usize| masks[i] & (1 << a) != 0;
            let rows = [0, 1, 2].map(|i| Case {
                history: histories[i],
                allowed: (0..3).filter(|&a| accepts(i, a)).collect(),
                evidence: i,
            });
            let report = common(Some(&moves), &rows, Complete).unwrap();
            let possible = (0..27usize)
                .any(|policy| (0..3).all(|i| accepts(i, policy / 3usize.pow(histories[i]) % 3)));
            assert_eq!(possible, report.values().all(|r| matches!(r, Covered(_))));
            solvable += usize::from(possible);
            for (history, result) in report {
                match result {
                    Covered(choices) => {
                        for a in &moves {
                            assert_eq!(
                                choices.contains(a),
                                (0..3)
                                    .filter(|&i| histories[i] == *history)
                                    .all(|i| accepts(i, *a))
                            );
                        }
                    }
                    Missing(Conflict::Incompatible { excluded_by }) => {
                        assert_eq!(excluded_by.len(), 3);
                        let kept: BTreeSet<_> = excluded_by.values().copied().copied().collect();
                        triples += usize::from(kept.len() == 3);
                        for (a, i) in excluded_by {
                            assert_eq!(histories[*i], *history);
                            assert!(!accepts(*i, *a));
                        }
                        for removed in &kept {
                            assert!((0..3).any(|a| kept
                                .iter()
                                .filter(|i| *i != removed)
                                .all(|&i| accepts(i, a))));
                        }
                    }
                    Missing(Conflict::NoMove(_)) | Unknown => panic!("complete, nonempty rows"),
                }
            }
        }
    }
    assert_eq!((solvable, triples), (1289, 6));
}
