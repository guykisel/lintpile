#[path = "../examples/grounded.rs"]
mod example;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use example::{check, dialogue, pickup_asset, response, Action, Build, Choice, Fact, Site, State};
use lintpile_core::{
    coverage::Coverage::{Covered, Missing, Unknown},
    grounded::{derive, Clause, Closure},
    Inventory::{Complete, Partial},
    Location,
};

fn clause<F: Ord>(establishes: F, requires: impl IntoIterator<Item = F>) -> Clause<F> {
    Clause {
        establishes,
        requires: requires.into_iter().collect(),
    }
}

// Independent of the solver's counters and parent links. Validate the actual
// source IDs, prerequisites, lack of extraneous steps and final conclusion.
fn replay<K: Ord + Copy + Debug, F: Ord + Debug>(
    clauses: &BTreeMap<K, Clause<F>>,
    result: &Closure<'_, K, F>,
    goal: &F,
) -> Vec<K> {
    let Covered(proof) = result.proof(goal) else {
        unreachable!("no proof of {goal:?}")
    };
    let mut established = BTreeSet::new();
    let mut used = BTreeSet::from([goal]);
    for &id in &proof {
        let step = &clauses[id];
        for prerequisite in &step.requires {
            assert!(
                established.contains(prerequisite),
                "unproven input at {id:?}"
            );
            used.insert(prerequisite);
        }
        assert!(established.insert(&step.establishes));
    }
    assert_eq!(established, used);
    proof.into_iter().copied().collect()
}

#[test]
fn compare_with_intersection_of_all_closed_models() {
    // Three atoms, each implied by any subset of the other two (including
    // a seed). Exhaust all 12-bit clause selections, not just rooted graphs.
    let universe = [1u8, 2, 4];
    let mut candidates = Vec::new();
    for output in universe {
        for inputs in 0..8 {
            if inputs & output == 0 {
                candidates.push((output, inputs));
            }
        }
    }
    assert_eq!(candidates.len(), 12);
    for mask in 0u16..4096 {
        let selected = candidates
            .iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0);
        let expected = (0..8)
            .filter(|model| {
                selected
                    .clone()
                    .all(|(_, &(output, inputs))| model & inputs != inputs || model & output != 0)
            })
            .fold(7, |a, b| a & b);
        let clauses = selected
            .map(|(i, &(output, inputs))| {
                (
                    i,
                    clause(output, universe.into_iter().filter(|bit| inputs & bit != 0)),
                )
            })
            .collect();
        let result = derive(&clauses, Complete);
        assert_eq!(
            result.facts().fold(0, |bits, f| bits | f),
            expected,
            "mask {mask}"
        );
        for goal in universe {
            if expected & goal == 0 {
                assert_eq!(result.proof(&goal), Missing(()));
            } else {
                replay(&clauses, &result, &goal);
            }
        }
    }
}

#[test]
fn alternative_recipes_share_inputs_but_cannot_bootstrap_a_cycle() {
    let mut build = Build {
        lines: BTreeMap::from([
            (10, clause("pack", ["shader", "texture"])),
            (20, clause("shader", ["tool", "pack"])),
            (30, clause("texture", ["tool"])),
            (40, clause("shader", ["tool"])),
            (50, clause("tool", [])),
            (60, clause("shader", ["tool"])),
        ]),
        inventory: Complete,
        required: BTreeMap::from([("pack", Location::file("release.toml"))]),
    };
    let result = derive(&build.lines, Complete);
    assert_eq!(replay(&build.lines, &result, &"pack"), [50, 30, 40, 10]);
    assert_eq!(check(&build).diagnostics, []);
    build.lines.remove(&40);
    assert_eq!(
        replay(&build.lines, &derive(&build.lines, Complete), &"pack"),
        [50, 30, 60, 10]
    );
    build.lines.remove(&60);
    let failure = check(&build);
    assert_eq!(failure.inventory, Complete);
    assert_eq!(failure.diagnostics.len(), 1);
    assert_eq!(failure.diagnostics[0].rule_id, "studio/unbuildable");
    assert_eq!(failure.diagnostics[0].location, build.required["pack"]);
    build.inventory = Partial;
    let partial = check(&build);
    assert_eq!(partial.inventory, Partial);
    assert_eq!(partial.diagnostics, []);
    let result = derive(&build.lines, Partial);
    assert_eq!(result.proof(&"pack"), Unknown);
    assert_eq!(replay(&build.lines, &result, &"texture"), [50, 30]);
}

fn trace_visits(mask: u8) -> BTreeSet<(u8, bool, bool)> {
    // Direct trace interpreter. A shortest simple path visits at most
    // eight distinct (room, gate, key) combinations.
    let mut visits = BTreeSet::from([(0, false, true)]);
    for _ in 0..7 {
        for (room, open, key) in visits.clone() {
            if room == 0 && mask & 1 != 0 {
                visits.insert((1, open, key));
            }
            if room == 0 && mask & 2 != 0 && key {
                visits.insert((1, true, false));
            }
            if room == 1 && mask & 0b1_0100 == 0b1_0100 {
                visits.insert((1, open, true));
            }
            if room == 1 && mask & 8 != 0 {
                visits.insert((0, open, key));
            }
        }
    }
    visits
}

#[test]
fn reachable_visits_match_explicit_traces_not_pooled_flags() {
    use Action::{TakeKey, Unlock, Walk};
    let entry = State {
        room: 0,
        open: false,
        key: true,
    };
    for mask in 0u8..32 {
        // Two independent entrances, a pickup and a return to the start.
        let choices = [(0, 1, Walk), (0, 1, Unlock), (1, 1, TakeKey), (1, 0, Walk)]
            .into_iter()
            .zip(1u32..)
            .filter(|(_, line)| mask & (1 << (line - 1)) != 0)
            .map(|((from, to, action), line)| (line, Choice { from, to, action }))
            .collect();
        let mut clauses = dialogue(entry, &choices);
        if mask & 16 != 0 {
            clauses.extend([pickup_asset(7)]);
        }
        let paths = derive(&clauses, Complete);
        let visits = trace_visits(mask);
        assert!(paths
            .facts()
            .filter_map(|f| match f {
                Fact::Visit(s) => Some((s.room, s.open, s.key)),
                Fact::PickupAsset => None,
            })
            .eq(visits.iter().copied()));
        let answer = response(&paths, 1);
        if visits.contains(&(1, true, true)) {
            let Covered(hit) = answer.active() else {
                unreachable!()
            };
            let proof = replay(&clauses, &paths, &Fact::Visit(hit.id));
            assert_eq!(
                proof,
                [
                    Site::Entry,
                    Site::Manifest(7),
                    Site::Choice {
                        line: 2,
                        before: entry
                    },
                    Site::Choice {
                        line: 3,
                        before: State {
                            room: 1,
                            open: true,
                            key: false
                        }
                    }
                ]
            );
        } else if visits.iter().any(|v| v.0 == 1) {
            assert_eq!(answer.active(), Missing(()));
            assert_eq!(response(&derive(&clauses, Partial), 1).active(), Unknown);
        } else {
            assert_eq!(answer.active(), Unknown);
        }
    }
}

#[test]
fn deep_chain_is_stack_safe_and_permutation_independent() {
    let end = 10_000u32;
    let make = |id: u32| (id, clause(id, id.checked_sub(1)));
    for lines in [
        (0..=end).map(make).collect(),
        (0..=end).rev().map(make).collect(),
    ] {
        let proof = replay(&lines, &derive(&lines, Complete), &end);
        assert!(proof.into_iter().eq(0..=end));
    }
}
