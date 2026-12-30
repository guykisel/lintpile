#[path = "../examples/scoped_records.rs"]
mod example;

use example::{tracks, validation, Attempt, Step, Track};
use lintpile_core::{
    coverage::Coverage::{self, Covered, Missing, Unknown},
    records::{inspect, NonUnique},
    Inventory::{Complete, Partial},
    Location, Span,
};

fn track(id: u32) -> Track {
    Track {
        release: 1,
        id,
        french: id & 4 != 0,
        channels: Some(if id & 2 == 0 { 1 } else { 2 }),
        rate: Some(if id & 1 == 0 { 44_100 } else { 48_000 }),
        site: Location::file("intro").with_span(Span::new(id as usize, id as usize + 1), None),
    }
}

#[test]
fn properties_must_coexist_on_the_same_track_in_the_same_release() {
    let mut pooled_false_passes = 0;
    for mask in 0u32..256 {
        let mut rows: Vec<_> = (0..8)
            .filter(|id| mask & (1 << id) != 0)
            .map(track)
            .collect();
        let expected = mask & 128 != 0;
        let pooled = rows.iter().any(|r| r.french)
            && rows.iter().any(|r| r.channels == Some(2))
            && rows.iter().any(|r| r.rate == Some(48_000));
        pooled_false_passes += usize::from(pooled && !expected);
        rows.push(Track {
            release: 2,
            ..track(7)
        });
        for _ in 0..2 {
            let records = tracks(1, Complete, &rows);
            match records.any() {
                Covered(hit) => {
                    assert!(expected);
                    assert_eq!(hit.id, 7);
                    assert_eq!(hit.evidence, &track(7).site);
                }
                Missing(()) => assert!(!expected),
                Unknown => panic!("all attributes known"),
            }
            assert_eq!(records.contrary().len(), (mask & 127).count_ones() as usize);
            rows.reverse();
        }
    }
    assert_eq!(pooled_false_passes, 90);
}

#[test]
fn incomplete_fields_and_colliding_ids_are_not_absence() {
    let mut rows = [track(7), track(7), track(7), track(3), track(6)];
    rows[1].french = false;
    rows[3].rate = None; // Non-French is already decisive.
    rows[4].rate = None;
    for _ in 0..2 {
        let records = tracks(1, Complete, &rows);
        assert_eq!(records.ambiguous(), &[7]);
        assert_eq!(records.unknown(), &[6]);
        assert_eq!(records.any(), Unknown);
        assert_eq!(records.exactly_one(), Unknown);
        let Missing(counter) = records.all() else {
            panic!()
        };
        assert_eq!(counter.id, 3);
        assert_eq!(counter.evidence, &track(3).site);
        rows.reverse();
    }
}

fn truth<H, M>(answer: &Coverage<H, M>) -> Option<bool> {
    match answer {
        Covered(_) => Some(true),
        Missing(_) => Some(false),
        Unknown => None,
    }
}

fn completions(
    state: impl Fn(usize) -> u8,
    inventory: lintpile_core::Inventory,
) -> [Option<bool>; 3] {
    let mut possible = [0; 3];
    for bits in 0..8 {
        let known: Vec<_> = (0..3)
            .filter(|&i| state(i) != 0)
            .map(|i| state(i) == 1 || (state(i) == 3 && bits & (1 << i) != 0))
            .collect();
        for extra in [vec![], vec![false], vec![true], vec![true, true]] {
            if inventory == Complete && !extra.is_empty() {
                continue;
            }
            let values = known.iter().chain(&extra);
            let hits = values.clone().filter(|&&yes| yes).count();
            for (i, yes) in [hits > 0, hits == values.count(), hits == 1]
                .into_iter()
                .enumerate()
            {
                possible[i] |= if yes { 1 } else { 2 };
            }
        }
    }
    assert!(possible.iter().all(|set| (1..=3).contains(set)));
    possible.map(|set| match set {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    })
}

#[test]
fn compare_quantifiers_with_all_small_completions() {
    // Each ID is absent, a match, a counterexample or unknown. Two extra
    // rows suffice to challenge uniqueness even from an empty partial scope.
    for mask in 0..64 {
        for inventory in [Complete, Partial] {
            let state = |i: usize| (mask >> (2 * i)) & 3;
            let rows = (0..3).filter(|&i| state(i) != 0).map(|i| ((), i, state(i)));
            let records = inspect(&(), inventory, rows, |v| match v {
                1 => Covered(()),
                2 => Missing(()),
                _ => Unknown,
            });
            let expected = completions(state, inventory);
            assert_eq!(
                [
                    truth(&records.any()),
                    truth(&records.all()),
                    truth(&records.exactly_one())
                ],
                expected,
                "{mask}, {inventory:?}"
            );
        }
    }
}

#[test]
fn partial_scope_can_prove_excess_with_stable_borrowed_witnesses() {
    let rows = [
        (1, 9, "late"),
        (1, 4, "middle"),
        (1, 2, "early"),
        (2, 2, "foreign"),
    ];
    let records = inspect(&1, Partial, rows, Covered::<_, ()>);
    let Missing(NonUnique::Multiple(a, b)) = records.exactly_one() else {
        panic!()
    };
    assert_eq!(
        (a.id, a.evidence, b.id, b.evidence),
        (2, "early", 4, "middle")
    );
    assert_eq!(records.matches().len(), 3);
    assert_eq!(records.any(), Covered(a));
    assert_eq!(records.all(), Unknown);
    let empty = tracks(1, Complete, &[]);
    assert_eq!(empty.exactly_one(), Missing(NonUnique::Absent));
}

const CURRENT: Attempt = Attempt {
    head: "current",
    run: 11,
    number: 2,
};
fn step(job: u64, success: Option<bool>) -> Step {
    Step {
        attempt: CURRENT,
        target: "windows",
        name: "fixtures",
        success,
        job,
    }
}

#[test]
fn validation_requires_one_occurrence_not_one_success() {
    let mut steps = vec![
        Step {
            attempt: Attempt {
                number: 1,
                ..CURRENT
            },
            ..step(1, Some(true))
        },
        Step {
            attempt: Attempt {
                head: "old",
                ..CURRENT
            },
            ..step(2, Some(true))
        },
        Step {
            attempt: Attempt { run: 10, ..CURRENT },
            ..step(3, Some(true))
        },
        Step {
            target: "linux",
            ..step(4, Some(true))
        },
        Step {
            name: "workspace",
            ..step(5, Some(true))
        },
    ];
    let check = |rows: &[Step]| truth(&validation(CURRENT, "windows", "fixtures", rows));
    assert_eq!(check(&steps), None);
    steps.push(step(6, None));
    assert_eq!(check(&steps), None);
    steps[5].success = Some(false);
    assert_eq!(check(&steps), Some(false));
    steps[5].success = Some(true);
    let Covered(hit) = validation(CURRENT, "windows", "fixtures", &steps) else {
        panic!()
    };
    assert_eq!(hit.job, 6);
    for other in [step(6, Some(true)), step(7, Some(false))] {
        steps.push(other);
        assert_eq!(check(&steps), None);
        steps.pop();
    }
}

#[test]
fn validation_keeps_each_target_step_pair_together() {
    let targets = ["ubuntu-latest", "windows-latest"];
    let names = ["Workspace tests", "Inline rule fixture tests"];
    for mask in 0..16 {
        let rows = std::array::from_fn::<_, 4, _>(|i| Step {
            target: targets[i / 2],
            name: names[i % 2],
            ..step(1 + (i / 2) as u64, Some(mask & (1 << i) != 0))
        });
        for (i, row) in rows.iter().enumerate() {
            let result = validation(CURRENT, row.target, row.name, &rows);
            assert_eq!(truth(&result), Some(mask & (1 << i) != 0));
        }
    }
}

#[test]
fn ambiguous_records_are_not_checked_and_cannot_certify_uniqueness() {
    let mut visited = Vec::new();
    let rows = [
        (1, 5, "first"),
        (1, 2, "valid"),
        (2, 5, "other"),
        (1, 5, "last"),
    ];
    let records = inspect(&1, Complete, rows, |value| {
        visited.push(value);
        Covered::<_, ()>(value)
    });
    assert_eq!(visited, ["valid"]);
    assert_eq!(records.ambiguous(), &[5]);
    assert_eq!(records.exactly_one(), Unknown);
    assert_eq!(records.all(), Unknown);
    assert_eq!(truth(&records.any()), Some(true));
    let other = inspect(&2, Complete, rows, Covered::<_, ()>);
    let Covered(only) = other.exactly_one() else {
        panic!()
    };
    assert_eq!((only.id, only.evidence), (5, "other"));
}
