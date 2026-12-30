#[path = "../examples/exclusive.rs"]
mod example;

use std::{collections::BTreeMap, fmt::Debug, ptr};

use example::{craft, positions, wave};
use lintpile_core::{
    Inventory::{Complete, Partial},
    Location, Span,
};
use lintpile_resolution::assignment::{assign, Fit, Outcome, Pool};

type Matrix = [[u8; 3]; 3]; // 0 forbidden, 1 confirmed, 2 possible

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Always,
    Sometimes,
    Never,
}

// Enumerate every independent completion, then all six injective assignments.
fn brute_force(matrix: Matrix) -> Verdict {
    let mut feasible = false;
    let mut failed = false;
    let unresolved = matrix.iter().flatten().filter(|&&x| x == 2).count();
    for mut bits in 0..(1u16 << unresolved) {
        let mut concrete = matrix;
        for cell in concrete.iter_mut().flatten().filter(|x| **x == 2) {
            *cell = u8::from(bits & 1 != 0);
            bits >>= 1;
        }
        let mut found = false;
        for i in 0..3 {
            for j in 0..3 {
                if i != j
                    && concrete[0][i] == 1
                    && concrete[1][j] == 1
                    && concrete[2][3 - i - j] == 1
                {
                    found = true;
                }
            }
        }
        feasible |= found;
        failed |= !found;
    }
    match (feasible, failed) {
        (true, false) => Verdict::Always,
        (true, true) => Verdict::Sometimes,
        (false, _) => Verdict::Never,
    }
}

fn replay<D: Ord + Debug, S: Ord + Debug, E>(
    demands: &Pool<D>,
    slots: &Pool<S>,
    matrix: Matrix,
    outcome: &Outcome<D, S, E>,
) -> Result<(), &'static str> {
    let expected = brute_force(matrix);
    let rows: BTreeMap<_, _> = demands.members.keys().zip(0..).collect();
    let cols: BTreeMap<_, _> = slots.members.keys().zip(0..).collect();
    match outcome {
        Outcome::Assigned(pairs) | Outcome::Conditional(pairs) => {
            let mut used = [false; 3];
            let mut possible = false;
            assert_eq!(pairs.len(), 3);
            for (i, pair) in pairs.iter().enumerate() {
                let (id, site) = pair.demand;
                let (position, origin) = pair.slot;
                assert_eq!(rows[id], i);
                assert!(ptr::eq(
                    site,
                    demands.members.get(id).ok_or("unknown demand")?
                ));
                assert!(ptr::eq(
                    origin,
                    slots.members.get(position).ok_or("unknown slot")?
                ));
                let j = cols[position];
                assert!(!used[j]);
                used[j] = true;
                let uncertain = matches!(pair.fit, Fit::Possible(_));
                assert_eq!(matrix[i][j], if uncertain { 2 } else { 1 });
                possible |= uncertain;
            }
            assert_eq!(possible, matches!(outcome, Outcome::Conditional(_)));
            assert_eq!(
                expected,
                if possible {
                    Verdict::Sometimes
                } else {
                    Verdict::Always
                }
            );
        }
        Outcome::Shortage {
            demands: group,
            slots: neighbors,
        } => {
            assert_eq!(expected, Verdict::Never);
            assert!(group.len() > neighbors.len());
            for (id, site) in group {
                assert!(ptr::eq(
                    *site,
                    demands.members.get(id).ok_or("unknown demand")?
                ));
            }
            let eligible: BTreeMap<_, _> = slots
                .members
                .iter()
                .filter(|(s, _)| group.keys().any(|d| matrix[rows[d]][cols[s]] != 0))
                .collect();
            assert_eq!(*neighbors, eligible);
        }
        Outcome::Incomplete => return Err("fixed membership"),
    }
    Ok(())
}

fn decode(mut code: usize, radix: usize) -> Matrix {
    std::array::from_fn(|_| {
        std::array::from_fn(|_| {
            let value = [0, 1, 2][code % radix];
            code /= radix;
            value
        })
    })
}

#[test]
fn all_independent_edge_completions_and_reordered_declarations() {
    let pool = |ids: [usize; 3]| Pool {
        members: ids
            .into_iter()
            .map(|i| (i, Location::file(format!("site{i}"))))
            .collect(),
        inventory: Complete,
    };
    let forward = pool([0, 1, 2]);
    let reverse = pool([2, 1, 0]);
    let mut totals = [0; 3];
    for code in 0..3usize.pow(9) {
        let matrix = decode(code, 3);
        let fit = |&i: &usize, &j: &usize| match matrix[i][j] {
            1 => Some(Fit::Confirmed((i, j))),
            2 => Some(Fit::Possible((i, j))),
            _ => None,
        };
        let actual = assign(&forward, &forward, fit);
        assert_eq!(actual, assign(&reverse, &reverse, fit));
        replay(&forward, &forward, matrix, &actual).unwrap();
        match actual {
            Outcome::Assigned(_) => totals[0] += 1,
            Outcome::Conditional(pairs) => {
                totals[1] += 1;
                for pair in pairs {
                    if let Fit::Possible(edge) = pair.fit {
                        assert_eq!(edge, (*pair.demand.0, *pair.slot.0));
                    }
                }
            }
            Outcome::Shortage { .. } => totals[2] += 1,
            Outcome::Incomplete => panic!(),
        }
    }
    assert_eq!(totals, [3619, 12013, 4051]);
}

#[test]
fn both_adapters_against_enumeration() {
    let names = ["a", "b", "c"];
    let requirements = positions("demands", "a\nb\nc");
    let hexes = [(0, 0), (0, 1), (1, 0)];
    let map = Pool {
        members: hexes
            .map(|hex| (hex, Location::file(format!("tile-{hex:?}"))))
            .into(),
        inventory: Complete,
    };
    for code in 0..512 {
        let matrix = decode(code, 2);
        let mut input = String::new();
        for (j, _) in hexes.iter().enumerate() {
            input.push('x');
            for (i, name) in names.iter().enumerate() {
                if matrix[i][j] == 1 {
                    input.push(' ');
                    input.push_str(name);
                }
            }
            input.push('\n');
        }
        let grid = positions("grid", &input);
        replay(
            &requirements,
            &grid,
            matrix,
            &craft(&requirements, &grid).unwrap(),
        )
        .unwrap();
        let zones = names
            .into_iter()
            .zip(matrix)
            .map(|(name, row)| {
                (
                    name,
                    hexes
                        .into_iter()
                        .zip(row)
                        .filter_map(|(h, ok)| (ok == 1).then_some(h))
                        .collect(),
                )
            })
            .collect();
        replay(
            &requirements,
            &map,
            matrix,
            &wave(&requirements, &map, &zones),
        )
        .unwrap();
    }
}

#[test]
fn identical_ingredients_use_different_positions_and_all_groups_must_match() {
    let recipe = positions("recipe", "red\nred wood");
    let grid = positions("grid", "red wood\nred");
    let Some(Outcome::Assigned(pairs)) = craft(&recipe, &grid) else {
        panic!()
    };
    assert_eq!(pairs[0].slot.1.span, Some(Span::new(9, 12)));
    assert_eq!(pairs[1].slot.1.span, Some(Span::new(0, 8)));
    let same = positions("grid", "red\nred");
    assert!(matches!(
        craft(&recipe, &same),
        Some(Outcome::Shortage { .. })
    ));
    let repeated = positions("recipe", "red\nred");
    assert!(matches!(
        craft(&repeated, &same),
        Some(Outcome::Assigned(_))
    ));
    assert!(craft(&recipe, &positions("grid", "red\n\n")).is_none());
}

#[test]
fn spare_hexes_do_not_repair_a_local_shortage() {
    let units = positions("wave", "騎\n騎\n騎\nboat");
    let mut free = Pool {
        members: [(1, 0), (2, 0), (3, 0), (4, 0), (4, 0)]
            .map(|hex| (hex, Location::file("map")))
            .into(),
        inventory: Complete,
    };
    let mut zones = BTreeMap::from([
        ("騎", [(1, 0), (2, 0)].into()),
        ("boat", [(3, 0), (4, 0)].into()),
    ]);
    let Outcome::Shortage { demands, slots } = wave(&units, &free, &zones) else {
        panic!()
    };
    assert_eq!(
        demands
            .values()
            .map(|site| site.span.unwrap().start)
            .collect::<Vec<_>>(),
        [0, 4, 8]
    );
    assert_eq!(
        slots.keys().copied().copied().collect::<Vec<_>>(),
        [(1, 0), (2, 0)]
    );
    free.inventory = Partial;
    assert!(matches!(wave(&units, &free, &zones), Outcome::Incomplete));
    free.inventory = Complete;
    zones.remove("騎");
    assert!(matches!(
        wave(&units, &free, &zones),
        Outcome::Conditional(_)
    ));
    zones.insert("騎", [(1, 0), (2, 0), (3, 0)].into());
    assert!(matches!(wave(&units, &free, &zones), Outcome::Assigned(_)));
}

#[test]
fn omitted_demands_and_omitted_slots_are_not_unknown_edges() {
    let mut demands = positions("units", "one");
    let mut slots = positions("slots", "two");
    let yes = |_: &_, _: &_| Some(Fit::Confirmed(()));
    demands.inventory = Partial;
    assert_eq!(assign(&demands, &slots, yes), Outcome::Incomplete);
    assert!(matches!(
        assign(&demands, &slots, |_, _| None::<Fit<()>>),
        Outcome::Shortage { .. }
    ));
    demands.inventory = Complete;
    slots.inventory = Partial;
    assert!(matches!(
        assign(&demands, &slots, yes),
        Outcome::Assigned(_)
    ));
    demands.members.clear();
    assert_eq!(assign(&demands, &slots, yes), Outcome::Assigned(vec![]));
}

#[test]
fn a_long_chain_exposes_the_whole_neighborhood_without_unrelated_slots() {
    let pool = |count| Pool {
        members: (0..count)
            .map(|i| (i, Location::file(format!("site-{i}"))))
            .collect(),
        inventory: Complete,
    };
    let demands = pool(65);
    let slots = pool(66);
    let mut calls = 0;
    let result = assign(&demands, &slots, |&unit, &slot| {
        calls += 1;
        if unit == 64 {
            return (slot == 65).then_some(Fit::Confirmed(()));
        }
        if slot < 63 && (slot == unit || slot + 1 == unit) {
            Some(Fit::Possible(()))
        } else {
            None
        }
    });
    let Outcome::Shortage { demands, slots } = result else {
        panic!()
    };
    assert_eq!(calls, 65 * 66);
    assert!(demands.keys().copied().copied().eq(0..64));
    assert!(slots.keys().copied().copied().eq(0..63));
}
