#[path = "../examples/transitions.rs"]
pub mod example;

use example::{artifacts, catalog, packs};
use lintpile_core::{
    coverage::Coverage::{Covered, Missing, Unknown},
    graph::transitions::Model,
    Inventory, Location,
};

const DIRECT: &[u8] = &[0, 3];
const BRIDGES: &[u8] = &[0, 1, 2, 3];

#[test]
fn replay_all_catalogs_and_bridge_subsets() {
    let all = packs([BRIDGES; 3]);
    let mut valid = 0;
    for (&state, status) in &all.states {
        // Independent suffix compatibility, without parsing JSON.
        let bad =
            (0..3).find(|&i| matches!((state[i], state[(i + 1) % 3]), (0 | 1, 3) | (2 | 3, 0)));
        match (status, bad) {
            (Covered(()), None) => valid += 1,
            (Missing(site), Some(i)) => {
                assert_eq!(site.path.as_str(), format!("{i}.json"));
                let s = site.span.unwrap();
                assert_eq!(
                    &catalog(i, state[i])[s.start..s.end],
                    format!("item_{}_{}", (i + 1) % 3, state[i] / 2)
                );
            }
            _ => panic!("{state:?}"),
        }
    }
    assert_eq!((all.states.len(), valid), (64, 28));
    for mask in 0..8usize {
        let versions = [1, 2, 4].map(|bit| if mask & bit == 0 { DIRECT } else { BRIDGES });
        let model = packs(versions);
        let Covered(route) = model.minimum([0; 3], [3; 3]) else {
            panic!()
        };
        assert_eq!(route.width, [3, 3, 3, 2, 3, 2, 2, 1][mask]);
        assert_eq!(route.states.first(), Some(&[0; 3]));
        assert_eq!(route.states.last(), Some(&[3; 3]));
        for pair in route.states.windows(2) {
            assert!(model.moves.contains_key(&(pair[0], pair[1])));
            assert!(matches!(model.states[&pair[1]], Covered(())));
            assert!((0..3).filter(|&i| pair[0][i] != pair[1][i]).count() <= route.width);
        }
        let cut = route.narrower.unwrap();
        assert_eq!(cut.cap + 1, route.width);
        assert!(cut.reachable.contains(&[0; 3]) && !cut.reachable.contains(&[3; 3]));
        for (from, to) in model.moves.keys() {
            if cut.reachable.contains(from)
                && !cut.reachable.contains(to)
                && (0..3).filter(|&i| from[i] != to[i]).count() <= cut.cap
            {
                assert_eq!(model.states[to], Missing(cut.blocked[to].clone()));
            }
        }
    }
}

#[test]
fn dual_exports_alone_do_not_fix_requests_or_guarantee_atomicity() {
    for versions in [&[0, 1, 3], &[0, 2, 3]] {
        let model = packs([versions; 3]);
        let Covered(route) = model.minimum([0; 3], [3; 3]) else {
            panic!()
        };
        assert_eq!(route.width, 3);
    }
    let mut visible = packs([DIRECT; 3]);
    visible
        .moves
        .retain(|(a, b), _| (0..3).filter(|&i| a[i] != b[i]).count() == 1);
    let Missing(cut) = visible.minimum([0; 3], [3; 3]) else {
        panic!()
    };
    assert_eq!(cut.blocked.len(), 3);
    // One immutable manifest selector, not three independently visible packs.
    let manifest = Model {
        states: [([0], Covered::<(), ()>(())), ([1], Covered(()))].into(),
        moves: [(([0], [1]), Location::file("manifest"))].into(),
        inventory: Inventory::Complete,
    };
    assert!(matches!(manifest.minimum([0],[1]),Covered(r) if r.width==1));
}

#[test]
fn one_way_precedence_and_pinned_readers() {
    let model = artifacts(&[0, 1, 2], None);
    let Covered(route) = model.minimum([0, 0], [2, 2]) else {
        panic!()
    };
    // Emit both before changing the reader, then remove old output.
    assert_eq!(route.states, [[0, 0], [1, 0], [1, 2], [2, 2]]);
    assert!(matches!(artifacts(&[0,2],None).minimum([0,0],[2,2]),Covered(r) if r.width==2));
    let old = Location::file("still-live.toml");
    let pinned = artifacts(&[0, 1, 2], Some(&old));
    let Missing(cut) = pinned.minimum([0, 0], [2, 2]) else {
        panic!()
    };
    assert_eq!(cut.blocked[&[2, 2]], &old);
    assert!(cut.reachable.contains(&[1, 2]));
    assert!(matches!(pinned.minimum([0,0],[0,0]),Covered(r) if r.width==0 && r.narrower.is_none()));
}

#[test]
fn uncertainty_only_matters_if_it_can_change_the_minimum() {
    let mut model = artifacts(&[0, 2], None);
    model.states.insert([0, 2], Unknown);
    assert!(matches!(model.minimum([0, 0], [2, 2]), Unknown));
    model.moves.remove(&([0, 2], [2, 2]));
    assert!(matches!(model.minimum([0,0],[2,2]),Covered(r) if r.width==2));
    model.inventory = Inventory::Partial;
    assert!(matches!(model.minimum([0, 0], [2, 2]), Unknown));
    model.inventory = Inventory::Complete;
    model.states.remove(&[2, 0]);
    assert!(matches!(model.minimum([0, 0], [2, 2]), Unknown));
}

#[test]
fn never_truncate_a_proof() {
    let mut chain = Model {
        states: (0..128).map(|i| ([i], Covered::<(), ()>(()))).collect(),
        moves: (0..127)
            .map(|i| (([i], [i + 1]), Location::file("steps")))
            .collect(),
        inventory: Inventory::Complete,
    };
    assert!(matches!(chain.minimum([0], [126]), Covered(_)));
    assert!(matches!(chain.minimum([0], [127]), Unknown));
    for i in 0..65 {
        for j in 0..65 {
            chain.moves.insert(([i], [j]), Location::file("all"));
        }
    }
    assert!(matches!(chain.minimum([0], [1]), Unknown));
    chain.moves.clear();
    chain.states.extend((128..257).map(|i| ([i], Covered(()))));
    assert!(matches!(chain.minimum([0], [0]), Unknown));
}
