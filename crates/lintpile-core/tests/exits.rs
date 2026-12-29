use std::collections::BTreeMap;

use lintpile_core::{
    effects::{apply, Origin, Passing, Step, Summary},
    exits::{
        analyze,
        Effect::*,
        Gap,
        Node::{self, *},
        Operand::*,
        Outcome,
    },
    Inventory,
};

type Op = Node<&'static str, &'static str, u8, usize>;

#[test]
fn only_a_shared_helper_replaces_the_callers_output() {
    // Independent consumer: a fallback write must reach the caller when
    // the normal producer is skipped. Ask the helper analysis which one did.
    let fallback = |passing| {
        let summary: Summary<_, _, (), _> = Summary {
            parameters: vec![("out", passing)],
            body: vec![(Step::Write { to: "out" }, 30)],
            returns: None,
            inventory: Inventory::Complete,
        };
        let trace = apply(
            &BTreeMap::from([("fill", summary)]),
            &"fill",
            &["result"],
            3,
        )
        .unwrap();
        match trace.output(&"result").unwrap() {
            Origin::Entry(_) => 3,
            Origin::Event(index) => {
                assert_eq!(trace.events()[*index].site, 30);
                2
            }
        }
    };
    for passing in [Passing::Snapshot, Passing::Shared] {
        let nodes: [Op; 4] = [
            Test {
                flag: "ready",
                yes: 1,
                no: fallback(passing),
            },
            Apply {
                effect: Set {
                    to: "result",
                    from: Value(1),
                },
                at: 20,
                next: 3,
            },
            Apply {
                effect: Set {
                    to: "result",
                    from: Value(2),
                },
                at: 30,
                next: 3,
            },
            End { at: 40 },
        ];
        let paths = analyze(&nodes, 0, &BTreeMap::from([("result", 0)]), 5);
        assert_eq!(paths.inventory(), Inventory::Complete);
        let [missing, ready] = paths.exits.as_slice() else {
            panic!()
        };
        assert!(!missing.choices["ready"]);
        assert_eq!(missing.outcome, Outcome::Fallthrough);
        assert_eq!(missing.at, 40);
        let expected = if passing == Passing::Shared {
            (2, Some(30))
        } else {
            (0, None)
        };
        assert_eq!(missing.value(&"result"), Some(&expected));
        assert_eq!(ready.value(&"result"), Some(&(1, Some(20))));
    }
}

#[test]
fn an_unexplored_sibling_cannot_erase_a_witness_or_certify_safety() {
    let mut nodes: [Op; 4] = [
        Test {
            flag: "ok",
            yes: 3,
            no: 1,
        },
        Apply {
            effect: Acquire(7),
            at: 21,
            next: 2,
        },
        End { at: 35 },
        Opaque { at: 42 },
    ];
    for (last, budget, gap) in [
        (Opaque { at: 42 }, 4, Gap::Opaque),
        (End { at: 42 }, 3, Gap::Limit),
        (
            Apply {
                effect: Release(Load("unknown")),
                at: 42,
                next: 2,
            },
            5,
            Gap::MissingValue,
        ),
        (
            Apply {
                effect: Release(Value(7)),
                at: 42,
                next: 2,
            },
            5,
            Gap::InvalidLifetime,
        ),
    ] {
        nodes[3] = last;
        let report = analyze(&nodes, 0, &BTreeMap::new(), budget);
        assert_eq!(report.first_gap, Some((3, gap)));
        assert_eq!(report.inventory(), Inventory::Partial);
        let [witness] = report.exits.as_slice() else {
            panic!()
        };
        assert_eq!(witness.path, [0, 1, 2]);
        assert_eq!(witness.at, 35);
        assert_eq!(witness.handles[&7].acquired, 21);
        assert_eq!(witness.handles[&7].released, None);
    }
}

#[test]
fn bound_expansion_and_reject_invalid_graphs() {
    let paths = |nodes: &[Op], budget| analyze(nodes, 0, &BTreeMap::new(), budget);
    assert_eq!(paths(&[], 0).first_gap, Some((0, Gap::Limit)));
    assert_eq!(paths(&[], 1).first_gap, Some((0, Gap::MissingNode)));
    let loop_back = Apply {
        effect: Return(None),
        at: 1,
        next: 0,
    };
    assert_eq!(paths(&[loop_back], 3).first_gap, Some((0, Gap::Cycle)));
    let mut chain: Vec<Op> = (0..128)
        .map(|i| Apply {
            effect: Set {
                to: "x",
                from: Value(1),
            },
            at: i,
            next: i + 1,
        })
        .collect();
    chain.push(End { at: 129 });
    assert_eq!(paths(&chain, 200).first_gap, Some((128, Gap::Limit)));
    assert_eq!(analyze(&chain, 1, &BTreeMap::new(), 128).first_gap, None);
    let slots: BTreeMap<_, _> = (0..129).map(|x| (x, 0)).collect();
    let end: [Node<(), usize, u8, usize>; 1] = [End { at: 0 }];
    assert_eq!(analyze(&end, 0, &slots, 1).first_gap, Some((0, Gap::Limit)));
}

#[test]
fn release_the_saved_handle_not_its_replacement() {
    let mut nodes: [Op; 6] = [
        Apply {
            effect: Acquire(7),
            at: 1,
            next: 1,
        },
        Apply {
            effect: Set {
                to: "saved",
                from: Load("slot"),
            },
            at: 2,
            next: 2,
        },
        Apply {
            effect: Acquire(8),
            at: 3,
            next: 3,
        },
        Apply {
            effect: Set {
                to: "slot",
                from: Value(8),
            },
            at: 4,
            next: 4,
        },
        Apply {
            effect: Release(Load("saved")),
            at: 5,
            next: 5,
        },
        End { at: 6 },
    ];
    let initial = BTreeMap::from([("slot", 7)]);
    for (name, released, live) in [("saved", 7, 8), ("slot", 8, 7)] {
        nodes[4] = Apply {
            effect: Release(Load(name)),
            at: 5,
            next: 5,
        };
        let report = analyze(&nodes, 0, &initial, 6);
        let exit = &report.exits[0];
        assert_eq!(exit.handles[&released].released, Some(5));
        assert_eq!(exit.handles[&live].released, None);
    }
    for (index, effect) in [(2, Acquire(7)), (5, Release(Value(8)))] {
        let mut invalid = nodes;
        invalid[index] = Apply {
            effect,
            at: 99,
            next: 5,
        };
        assert_eq!(
            analyze(&invalid, 0, &initial, 6).first_gap,
            Some((index, Gap::InvalidLifetime))
        );
    }
}
