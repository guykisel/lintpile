#[path = "../examples/distinctions.rs"]
pub mod examples;
use examples::{
    catalogs, vault, vault_step,
    Command::{Enter, Inspect, Use},
    Edit::{Query, Switch, ToggleX, ToggleY},
    Field::{Phase, A, B},
    Vault,
    Version::{Inspection, Original},
};
use lintpile_core::{
    coverage::Coverage::{Covered, Missing, Unknown},
    distinctions::{
        agreement, analyze, Alternatives, Effect, Minimality,
        Transition::{self, Emit, Illegal},
    },
    protocol::{Rule, Step},
    Inventory::{Complete, Partial},
};
use std::collections::BTreeSet;

#[test]
fn adding_an_observer_breaks_phase_saves() {
    let old = vault(Original).unwrap();
    let new = vault(Inspection).unwrap();
    assert_eq!(old.conflicts.len(), 16);
    assert_eq!(new.conflicts.len(), 24);
    assert_eq!(
        old.alternatives,
        Alternatives::Complete([[Phase].into(), [A, B].into()].into())
    );
    assert_eq!(
        new.alternatives,
        Alternatives::Complete([[A, B].into(), [A, Phase].into(), [B, Phase].into()].into())
    );
    let pair = [false, true].map(|v| Vault {
        bits: [v, v, false],
        inside: false,
    });
    assert!(!old.conflicts.contains_key(&pair.into()));
    let conflict = &new.conflicts[&pair.into()];
    assert_eq!(conflict.differing, [A, B].into());
    assert_eq!(conflict.witness.first.input, Inspect);
    assert_eq!(conflict.witness.first.left.site.path, "inspect");
    for (version, report) in [(Original, old), (Inspection, new)] {
        for (mut cursor, c) in report.conflicts {
            let w = c.witness;
            assert_eq!(w.minimality, Minimality::Shortest);
            assert_eq!(w.prefix.len(), 1);
            assert_eq!(w.prefix[0].input, Enter);
            assert_eq!(w.prefix[0].left.output, w.prefix[0].right.output);
            assert_ne!(w.first.left.output, w.first.right.output);
            for edge in w.prefix.iter().chain([&w.first]) {
                assert_eq!(edge.from, cursor);
                for (s, e) in [(cursor.0, &edge.left), (cursor.1, &edge.right)] {
                    let Emit(actual) = vault_step(s, edge.input, version) else {
                        panic!()
                    };
                    assert_eq!(
                        (actual.next, actual.output, actual.site),
                        (e.next, e.output, e.site.clone())
                    );
                }
                cursor = (edge.left.next, edge.right.next);
            }
        }
    }
}

#[test]
fn a_fixed_probe_misses_twelve_edit_sensitive_pairs() {
    let frozen = catalogs(&[Query].into()).unwrap();
    let editable = catalogs(&[ToggleX, ToggleY, Switch, Query].into()).unwrap();
    assert_eq!((frozen.conflicts.len(), editable.conflicts.len()), (16, 28));
    for (&pair, c) in &editable.conflicts {
        assert_eq!(
            c.witness.prefix.is_empty(),
            frozen.conflicts.contains_key(&pair)
        );
        assert!(c.witness.prefix.len() <= 1);
        assert_eq!(c.witness.first.input, Query);
    }
    let pair = ([true, true, false], [true, true, true]);
    let w = &editable.conflicts[&pair].witness;
    assert_eq!(w.prefix[0].input, ToggleX);
    assert_eq!(w.prefix[0].right.site.path, "catalog_x");
    assert_eq!(
        editable.alternatives,
        Alternatives::Complete([[0, 1, 2].into()].into())
    );
}

#[test]
fn illegal_is_not_missing_data_or_observable_rejection() {
    let pair = [false, true].map(|v| Vault {
        bits: [v, false, false],
        inside: false,
    });
    let alphabet = [Use, Enter, Inspect].into();
    for states in [(pair[0], pair[1]), (pair[1], pair[0])] {
        for absent in [false, true] {
            let Missing(w) = agreement(states, &alphabet, Complete, |s, c| {
                if c == Use && !s.inside && !s.bits[0] {
                    if absent {
                        Transition::Unknown
                    } else {
                        Illegal
                    }
                } else {
                    vault_step(s, c, Inspection)
                }
            }) else {
                panic!()
            };
            assert_eq!(w.prefix.len(), 1);
            assert_eq!(w.first.input, Use);
            assert_eq!(
                w.minimality,
                if absent {
                    Minimality::UpperBound
                } else {
                    Minimality::Shortest
                }
            );
        }
    }
    let inputs = [Use].into();
    assert!(matches!(
        agreement((0, 1), &inputs, Complete, |_, _| {
            Transition::<_, (), ()>::Unknown
        }),
        Unknown
    ));
    assert!(matches!(
        agreement((0, 1), &inputs, Partial, |_, _| {
            Transition::<_, (), ()>::Illegal
        }),
        Unknown
    ));
}

#[test]
fn check_emissions_even_on_self_loops_and_merged_successors() {
    for merge in [false, true] {
        for same in [false, true] {
            let outcome = agreement((0, 1), &[()].into(), Complete, |s, ()| {
                Emit(Effect {
                    next: if merge { 0 } else { s },
                    output: if same { 0 } else { s },
                    site: s,
                })
            });
            if same {
                assert!(matches!(outcome, Covered(())));
            } else {
                let Missing(w) = outcome else { panic!() };
                assert!(w.prefix.is_empty());
                assert_eq!((w.first.left.site, w.first.right.site), (0, 1));
            }
        }
    }
}

#[test]
fn invalidation_is_a_modeled_abstention_not_an_unknown_edge() {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Event {
        Begin,
        End,
    }
    use Event::{Begin, End};
    // None is an invalidated key; Some(false) is known idle.
    let idle = [Some(false); 4];
    let mut retained = idle;
    retained[1] = None;
    let alphabet = (0..4).flat_map(|k| [(k, Begin), (k, End)]).collect();
    let Missing(w) = agreement(
        (retained, idle),
        &alphabet,
        Complete,
        |mut state, (k, event)| {
            let output = match (state[k], event) {
                (None, _) => None,
                (Some(false), End) => Some("not active"),
                (Some(true), Begin) => Some("already active"),
                (Some(_), _) => {
                    state[k] = Some(event == Begin);
                    None
                }
            };
            Emit(Effect {
                next: state,
                output,
                site: k,
            })
        },
    ) else {
        panic!()
    };
    assert_eq!(w.first.input, (1, End));
    assert!(w.prefix.is_empty());
    // Replay on the actual protocol engine. Reset D does not restore B.
    let rule = Rule {
        transition: |active, event| match (active, event) {
            (None, Begin) => Step::Enter(()),
            (None, End) => Step::Reject("not active"),
            (Some(()), Begin) => Step::Reject("already active"),
            (Some(()), End) => Step::Complete,
        },
        unfinished: |()| Some("outstanding"),
    };
    for (keep, e) in [(true, w.first.left), (false, w.first.right)] {
        let mut trace = rule.start();
        if keep {
            trace.invalidate(1);
        }
        trace.reset(&3);
        assert_eq!(trace.observe(1, End, 0).map(|v| v.reason), e.output);
        assert_eq!(trace.finish().count(), 0);
    }
}

#[test]
fn no_conflicts_is_not_an_empty_conflict() {
    let run = |inventory, same| {
        analyze(
            &[0, 1].into(),
            inventory,
            &[0].into(),
            |_, _| false,
            |_| {
                if same {
                    Covered(())
                } else {
                    Missing("witness")
                }
            },
        )
        .unwrap()
    };
    assert_eq!(
        run(Complete, true).alternatives,
        Alternatives::Complete([BTreeSet::new()].into())
    );
    assert_eq!(
        run(Complete, false).alternatives,
        Alternatives::Complete(BTreeSet::new())
    );
    let partial = run(Partial, false);
    assert_eq!(partial.alternatives, Alternatives::Incomplete);
    assert_eq!(partial.conflicts[&(0, 1)].witness, "witness");
    let mixed = analyze(
        &[0, 1, 2].into(),
        Complete,
        &[()].into(),
        |s, ()| s,
        |pair| if pair == (0, 1) { Missing(()) } else { Unknown },
    )
    .unwrap();
    assert_eq!(mixed.alternatives, Alternatives::Incomplete);
    assert_eq!(mixed.conflicts.len(), 1);
}

#[test]
fn limits_cannot_certify_agreement_or_truncate_a_family() {
    let advance = |s: u32, i| {
        Emit(Effect {
            next: s + 1,
            output: (),
            site: i,
        })
    };
    assert!(matches!(
        agreement((0, 1), &[0].into(), Complete, advance),
        Unknown
    ));
    let quiet = |s, i| {
        Emit(Effect {
            next: s,
            output: (),
            site: i,
        })
    };
    assert!(matches!(
        agreement((0, 1), &(0..32).collect(), Complete, quiet),
        Covered(())
    ));
    assert!(matches!(
        agreement((0, 1), &(0..33).collect(), Complete, quiet),
        Unknown
    ));
    assert!(matches!(
        agreement((0u32, 1), &(0..32).collect(), Complete, |s, i| Emit(
            Effect {
                next: (32 * s + i) % 4096,
                output: (),
                site: i
            }
        )),
        Unknown
    ));
    // Three groups of four fields. Each group must hit every triple:
    // six choices of two per group, hence 216 minimal solutions.
    let limited = analyze(
        &(0..=12).collect(),
        Complete,
        &(0..12).collect(),
        |s, f| s != 0 && (s - 1) / 4 == f / 4 && s - 1 != f,
        |(a, _)| if a == 0 { Missing(()) } else { Covered(()) },
    )
    .unwrap();
    assert_eq!(limited.conflicts.len(), 12);
    assert_eq!(limited.alternatives, Alternatives::OutputLimit);
}

#[test]
fn trace_at_the_limit_keeps_both_paths_in_forward_order() {
    let Missing(w) = agreement(
        ((0, false), (0, true)),
        &[()].into(),
        Complete,
        |(tick, flag), ()| {
            Emit(Effect {
                next: (tick + 1, flag),
                output: flag && tick == 127,
                site: tick,
            })
        },
    ) else {
        panic!()
    };
    assert_eq!(w.prefix.len(), 127);
    assert_eq!(w.first.left.site, 127);
    for (tick, step) in w.prefix.iter().enumerate() {
        assert_eq!(step.from, ((tick, false), (tick, true)));
        assert_eq!(step.right.next, (tick + 1, true));
    }
}

#[test]
fn enough_information_does_not_validate_a_restore() {
    let source = Vault {
        bits: [true, false, false],
        inside: false,
    };
    let restore = |phase| Vault {
        bits: [false, phase, true],
        inside: false,
    };
    let phase = source.bits[0] ^ source.bits[1];
    let check = |saved| {
        agreement(
            (source, restore(saved)),
            &[Enter, Use].into(),
            Complete,
            |s, i| vault_step(s, i, Original),
        )
    };
    assert!(matches!(check(phase), Covered(())));
    assert!(matches!(check(false), Missing(_)));
}

#[test]
fn refuse_oversized_or_unspecified_fact_domains() {
    let check = |n, m| {
        analyze(
            &(0..n).collect(),
            Complete,
            &(0..m).collect(),
            |s, f| s == f,
            |_| Covered::<(), ()>(()),
        )
    };
    assert!(check(0, 1).is_none());
    assert!(check(16, 12).is_some());
    assert!(check(17, 12).is_none());
    assert!(check(16, 13).is_none());
}
