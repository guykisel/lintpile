use lintpile_core::{
    writeback::{
        observe,
        Access::{Borrow, ContainerCopy, Copy, DefensiveCopy, Dereference},
        Step::{self, Bind, Insert, Root, Transfer, Write},
        TransferMode::{Replace, Union},
        Unknown,
        Value::{Link, Plain, Set},
    },
    Inventory::{Complete, Partial},
    Span,
};

#[test]
fn mutation_destination_and_survival_are_separate_questions() {
    for access in [Copy, DefensiveCopy, ContainerCopy, Borrow] {
        let steps = [
            (Root(0, Plain), Span::new(0, 5)),
            (
                Bind {
                    from: 0,
                    into: 1,
                    access,
                },
                Span::new(9, 12),
            ),
            (
                Bind {
                    from: 1,
                    into: 2,
                    access: Borrow,
                },
                Span::new(17, 20),
            ),
            (Write(2, Plain), Span::new(22, 27)),
            (
                Transfer {
                    from: 1,
                    to: 0,
                    mode: Replace,
                },
                Span::new(29, 33),
            ),
            (Write(0, Plain), Span::new(36, 40)),
        ];
        for (len, reaches) in [(4, access == Borrow), (5, true), (6, false)] {
            let read = observe(&steps[..len], 0, Complete, len).unwrap();
            let hit = &read.events[3];
            assert_eq!(hit.storage, i32::from(access != Borrow));
            assert_eq!(hit.contributes, reaches);
            assert_eq!(hit.site, &Span::new(22, 27));
            assert_eq!(
                read.events[1].step,
                Bind {
                    from: 0,
                    into: 1,
                    access
                }
            );
            assert_eq!(read.events[1].site, &Span::new(9, 12));
            assert!(!read.events[2].contributes);
            if len > 4 {
                assert_eq!(read.events[4].contributes, len == 5);
            }
        }
    }
}

#[test]
fn copying_a_slot_keeps_its_link_but_not_future_replacements() {
    let steps = [
        Root("old", Plain),
        Root("next", Plain),
        Root("owner", Link("old")),
        Bind {
            from: "owner",
            into: "clone",
            access: ContainerCopy,
        },
        Bind {
            from: "clone",
            into: "saved",
            access: Dereference,
        },
        Write("clone", Link("next")),
        Write("saved", Plain),
        Transfer {
            from: "clone",
            to: "owner",
            mode: Replace,
        },
        Bind {
            from: "owner",
            into: "now",
            access: Dereference,
        },
    ]
    .map(|s| (s, ()));
    let before = observe(&steps[..7], "owner", Complete, 10).unwrap();
    assert!(!before.events[5].contributes);
    let slot = observe(&steps, "owner", Complete, 10).unwrap();
    assert!(slot.events[5].contributes);
    assert!(!slot.events[6].contributes);
    let old = observe(&steps, "saved", Complete, 10).unwrap();
    assert_eq!(old.storage, "old");
    assert!(old.events[6].contributes);
    let current = observe(&steps, "now", Complete, 10).unwrap();
    assert_eq!(current.storage, "next");
    assert!(!current.events[6].contributes);
    assert!(current.events[1].contributes);
}

#[test]
fn copied_proxy_can_change_shared_state_without_replacing_the_owner() {
    let path = [
        Root(0, Plain),
        Root(1, Link(0)),
        Bind {
            from: 1,
            into: 2,
            access: Copy,
        },
        Bind {
            from: 2,
            into: 3,
            access: Copy,
        },
        Bind {
            from: 3,
            into: 4,
            access: Dereference,
        },
        Write(4, Plain),
        Root(5, Plain),
        Write(5, Plain),
    ]
    .map(|s| (s, ()));
    let hp = observe(&path, 0, Complete, 8).unwrap();
    assert_eq!(hp.events[5].storage, 0);
    assert!(hp.events[5].contributes);
    assert!(!hp.events[7].contributes); // unrelated log, not a receiver write
    let proxy = observe(&path, 1, Complete, 8).unwrap();
    assert!(proxy.events[1].contributes);
    assert!(!proxy.events[5].contributes);
}

#[test]
fn replacing_a_manifest_can_lose_even_the_helpers_direct_owner_update() {
    for (target, mode, expected) in [
        (1, None, vec![10, 20]),
        (1, Some(Union), vec![10, 20, 30]),
        (1, Some(Replace), vec![10, 30]),
        (0, None, vec![10, 20, 30]),
        (0, Some(Union), vec![10, 20, 30]),
        (0, Some(Replace), vec![10]),
    ] {
        let mut path = vec![
            (Root(0, Set), 10),
            (
                Bind {
                    from: 0,
                    into: 1,
                    access: Copy,
                },
                0,
            ),
            (Insert(0), 20),
            (
                Bind {
                    from: target,
                    into: 2,
                    access: Borrow,
                },
                0,
            ),
            (Insert(2), 30),
        ];
        if let Some(mode) = mode {
            path.push((
                Transfer {
                    from: 1,
                    to: 0,
                    mode,
                },
                0,
            ));
        }
        let read = observe(&path, 0, Complete, 6).unwrap();
        let labels: Vec<_> = read
            .events
            .iter()
            .filter(|e| e.contributes && *e.site != 0)
            .map(|e| *e.site)
            .collect();
        assert_eq!(labels, expected);
        assert_eq!(read.events[4].storage, target);
    }
}

#[test]
fn shared_ancestry_is_reported_once_without_recursive_expansion() {
    let mut path = vec![(Root(0, Set), 0)];
    for i in 1..4096 {
        path.push((
            Transfer {
                from: 0,
                to: 0,
                mode: Union,
            },
            i,
        ));
    }
    let read = observe(&path, 0, Complete, path.len()).unwrap();
    assert_eq!(read.events.len(), 4096);
    assert!(read.events.iter().all(|e| e.contributes));
    assert!(matches!(
        observe(&path, 0, Complete, path.len() - 1),
        Err(Unknown::Limit)
    ));
}

#[test]
fn no_clean_prefix_for_missing_evidence_or_incompatible_shapes() {
    let root: Step<u8> = Root(0, Plain);
    let valid = [(root, ()), (Write(0, Plain), ())];
    assert!(matches!(
        observe(&valid, 0, Partial, 2),
        Err(Unknown::Partial)
    ));
    assert!(matches!(
        observe(&valid, 1, Complete, 2),
        Err(Unknown::Binding)
    ));
    for (bad, reason) in [
        (root, Unknown::Binding),
        (Root(1, Link(9)), Unknown::Binding),
        (
            Bind {
                from: 0,
                into: 0,
                access: Borrow,
            },
            Unknown::Binding,
        ),
        (
            Transfer {
                from: 1,
                to: 0,
                mode: Replace,
            },
            Unknown::Binding,
        ),
        (Write(0, Link(0)), Unknown::Shape),
        (
            Bind {
                from: 0,
                into: 1,
                access: Dereference,
            },
            Unknown::Shape,
        ),
        (Insert(0), Unknown::Shape),
        (
            Transfer {
                from: 0,
                to: 0,
                mode: Union,
            },
            Unknown::Shape,
        ),
    ] {
        let path = [valid[0], valid[1], (bad, ())];
        assert_eq!(observe(&path, 0, Complete, 3).err(), Some(reason));
    }
}
