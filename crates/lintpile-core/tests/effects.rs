use std::collections::BTreeMap;

use lintpile_core::{
    effects::{
        apply, Effect, Origin,
        Passing::{self, Shared, Snapshot},
        Step::{self, Assign, Call, Save, Write},
        Storage, Summary, Unknown,
    },
    Inventory,
};

type Body = Summary<&'static str, char, (), u8>;
fn body(parameters: Vec<(char, Passing)>, steps: Vec<(Step<&'static str, char, ()>, u8)>) -> Body {
    Summary {
        parameters,
        body: steps,
        returns: None,
        inventory: Inventory::Complete,
    }
}

// A drawing helper must leave the caller's tint alone. Its scratch argument
// may be private, shared or the very same storage as the tint.
#[test]
fn a_restore_only_works_if_the_saved_value_survives() {
    let draw = body(
        vec![('t', Shared), ('s', Shared)],
        vec![
            (Assign { from: 't', to: 's' }, 10),
            (Write { to: 't' }, 11),
            (Assign { from: 's', to: 't' }, 12),
        ],
    );
    let mut functions = BTreeMap::from([("draw", draw)]);
    let distinct = apply(&functions, &"draw", &['A', 'B'], 6).unwrap();
    assert_eq!(distinct.output(&'A'), Some(&Origin::Entry('A')));
    assert_eq!(distinct.output(&'B'), Some(&Origin::Entry('A')));
    let aliased = apply(&functions, &"draw", &['A', 'A'], 6).unwrap();
    assert_eq!(aliased.output(&'A'), Some(&Origin::Event(1)));
    assert_eq!(aliased.output(&'B'), None);
    assert_eq!(aliased.events()[1].site, 11);
    functions.get_mut("draw").unwrap().parameters[1].1 = Snapshot;
    let repaired = apply(&functions, &"draw", &['A', 'A'], 6).unwrap();
    assert_eq!(repaired.output(&'A'), Some(&Origin::Entry('A')));
    assert!(matches!(
        repaired.events()[0].destination,
        Storage::Local { binding: 's', .. }
    ));
}

#[test]
fn a_returned_snapshot_can_be_written_back_but_a_later_write_wins() {
    let mut adjust = body(vec![('v', Snapshot)], vec![(Write { to: 'v' }, 7)]);
    adjust.returns = Some('v');
    let export = body(
        vec![('v', Shared)],
        vec![
            (
                Call {
                    function: "adjust",
                    arguments: vec!['v'],
                    into: Some('a'),
                },
                1,
            ),
            (
                Call {
                    function: "adjust",
                    arguments: vec!['v'],
                    into: Some('b'),
                },
                2,
            ),
            (Assign { from: 'a', to: 'v' }, 3),
            (
                Save {
                    from: 'v',
                    into: 's',
                },
                4,
            ),
            (Assign { from: 'b', to: 'v' }, 5),
        ],
    );
    let mut functions = BTreeMap::from([("adjust", adjust), ("export", export)]);
    functions.get_mut("export").unwrap().returns = Some('s');
    let result = apply(&functions, &"export", &['v'], 100).unwrap();
    let events = result.events();
    assert_eq!(events.len(), 5);
    assert_eq!(events[0].calls, [1]);
    assert_eq!(events[1].calls, [2]);
    assert_ne!(events[0].destination, events[1].destination);
    assert_eq!(events[2].destination, Storage::Caller('v'));
    assert_eq!(events[2].origin, Origin::Event(0));
    assert!(matches!(
        events[3].effect,
        Effect::Transfer {
            from: Storage::Caller('v')
        }
    ));
    assert_eq!(result.returned(), Some(&Origin::Event(0)));
    assert_eq!(result.output(&'v'), Some(&Origin::Event(1)));
}

#[test]
fn no_prefix_on_rejection_and_no_reuse_of_a_changed_body() {
    let root = body(
        vec![('x', Shared)],
        vec![
            (Write { to: 'x' }, 1),
            (
                Call {
                    function: "helper",
                    arguments: vec!['x'],
                    into: Some('r'),
                },
                2,
            ),
        ],
    );
    let mut program = BTreeMap::from([("root", root)]);
    let error = |p: &BTreeMap<_, Body>| apply(p, &"root", &['a'], 100).err();
    assert_eq!(error(&program), Some(Unknown::MissingFunction));
    program.insert("helper", body(vec![], vec![]));
    assert_eq!(error(&program), Some(Unknown::Arity));
    program.insert("helper", body(vec![('x', Shared)], vec![]));
    assert_eq!(error(&program), Some(Unknown::MissingReturn));
    program.get_mut("helper").unwrap().returns = Some('q');
    assert_eq!(error(&program), Some(Unknown::Binding));
    program.get_mut("helper").unwrap().returns = Some('x');
    assert_eq!(error(&program), None);
    assert_eq!(
        apply(&program, &"root", &['a'], 5).err(),
        Some(Unknown::Limit)
    );
    let helper = program.get_mut("helper").unwrap();
    helper.body.push((
        Call {
            function: "root",
            arguments: vec!['x'],
            into: None,
        },
        3,
    ));
    assert_eq!(error(&program), Some(Unknown::Recursion));
    program.get_mut("helper").unwrap().inventory = Inventory::Partial;
    assert_eq!(error(&program), Some(Unknown::Partial));
}

#[test]
fn duplicate_bindings_and_ambiguous_writes_are_not_last_wins() {
    for invalid in [
        body(vec![('x', Shared), ('x', Snapshot)], vec![]),
        body(
            vec![('x', Shared), ('y', Shared)],
            vec![(
                Save {
                    from: 'y',
                    into: 'x',
                },
                1,
            )],
        ),
        body(
            vec![('x', Shared), ('y', Shared)],
            vec![(Write { to: 'z' }, 1)],
        ),
    ] {
        assert_eq!(
            apply(&BTreeMap::from([("f", invalid)]), &"f", &['a', 'b'], 10).err(),
            Some(Unknown::Binding)
        );
    }
}

#[test]
fn bound_deep_and_wide_expansion() {
    fn chain(depth: usize, fanout: usize) -> BTreeMap<usize, Summary<usize, u8, (), usize>> {
        (0..depth)
            .map(|n| {
                let body = if n + 1 == depth {
                    vec![]
                } else {
                    (0..fanout)
                        .map(|i| {
                            (
                                Call {
                                    function: n + 1,
                                    arguments: vec![],
                                    into: None,
                                },
                                i,
                            )
                        })
                        .collect()
                };
                (
                    n,
                    Summary {
                        parameters: vec![],
                        body,
                        returns: None,
                        inventory: Inventory::Complete,
                    },
                )
            })
            .collect()
    }
    assert!(apply(&chain(32, 1), &0, &[], 63).is_ok());
    assert_eq!(
        apply(&chain(33, 1), &0, &[], 1000).err(),
        Some(Unknown::Limit)
    );
    assert_eq!(
        apply(&chain(30, 2), &0, &[], 100).err(),
        Some(Unknown::Limit)
    );
}
