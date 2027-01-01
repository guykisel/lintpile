//! Finite positive derivations for one snapshot and configuration. All facts
//! must be persistent and jointly usable. Encode a mutable state as a whole
//! (e.g. `Reached(room, flags)`), not as independently accumulating flags.
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::{coverage::Coverage, Inventory};

/// An empty requirement set asserts a seed. Separate clauses with the same
/// conclusion are alternatives. Keys in the input map identify source sites.
#[derive(Debug)]
pub struct Clause<F> {
    pub requires: BTreeSet<F>,
    pub establishes: F,
}

/// One first justification per proven fact, in discovery order. No recursive
/// provider requests or recursion on the Rust stack.
#[must_use]
pub struct Closure<'a, K, F> {
    inventory: Inventory,
    steps: Vec<(&'a K, &'a Clause<F>)>,
    known: BTreeMap<&'a F, usize>,
}

/// Compute the least set closed under all clauses. Validate unique, stable
/// occurrence IDs before building the map. Partial permits omitted clauses,
/// not changes to supplied ones. Never drop an unknown prerequisite to make
/// a clause usable: omit the whole clause and mark the input partial.
///
/// Seeds enter the queue in key order. Each newly established fact wakes its
/// dependents in key order, once per prerequisite. Storage is linear in the
/// input size; ordered map operations add logarithmic lookup cost.
pub fn derive<K, F: Ord>(
    clauses: &BTreeMap<K, Clause<F>>,
    inventory: Inventory,
) -> Closure<'_, K, F> {
    let mut ready = VecDeque::new();
    let mut waiting = BTreeMap::<_, Vec<usize>>::new();
    let mut pending = Vec::new();
    for (id, clause) in clauses {
        if clause.requires.is_empty() {
            ready.push_back((id, clause));
        } else {
            for fact in &clause.requires {
                waiting.entry(fact).or_default().push(pending.len());
            }
            pending.push((id, clause, clause.requires.len()));
        }
    }
    let mut steps = Vec::new();
    let mut known = BTreeMap::new();
    while let Some((id, clause)) = ready.pop_front() {
        let fact = &clause.establishes;
        let std::collections::btree_map::Entry::Vacant(slot) = known.entry(fact) else {
            continue;
        };
        slot.insert(steps.len());
        steps.push((id, clause));
        if let Some(indices) = waiting.remove(fact) {
            for index in indices {
                let (key, dependent, count) = &mut pending[index];
                *count -= 1;
                if *count == 0 {
                    ready.push_back((*key, *dependent));
                }
            }
        }
    }
    Closure {
        inventory,
        steps,
        known,
    }
}

impl<'a, K, F: Ord> Closure<'a, K, F> {
    pub fn inventory(&self) -> Inventory {
        self.inventory
    }

    /// Distinct proven facts in fact order, even on partial input.
    pub fn facts(&self) -> impl Iterator<Item = &'a F> + '_ {
        self.known.keys().copied()
    }

    /// One replayable proof in prerequisite-first order, including each
    /// shared dependency once. Not necessarily the smallest proof. Absence
    /// requires a complete model; a positive proof survives omissions.
    pub fn proof(&self, goal: &F) -> Coverage<Vec<&'a K>> {
        let Some(&index) = self.known.get(goal) else {
            return match self.inventory {
                Inventory::Complete => Coverage::Missing(()),
                Inventory::Partial => Coverage::Unknown,
            };
        };
        let mut needed = BTreeSet::from([index]);
        let mut proof = Vec::new();
        while let Some(i) = needed.pop_last() {
            let (id, clause) = self.steps[i];
            proof.push(id);
            // Every prerequisite was discovered earlier. Descending indices
            // ensure all uses are visited before a shared cause is expanded.
            needed.extend(clause.requires.iter().map(|fact| self.known[fact]));
        }
        proof.reverse();
        Coverage::Covered(proof)
    }
}
