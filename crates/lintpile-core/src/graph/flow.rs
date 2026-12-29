//! Check one fact on every finite path to a program point. Edges represent
//! operations; nodes are points *between* operations, including effective exits.
//! Only combine paths known to be feasible. Resolve correlated choices in the
//! target or split nodes by context before joining. This is not a parser.
use std::collections::{btree_map::Entry, BTreeMap, VecDeque};

use super::{ConditionalGraph, Edge};
use crate::Inventory;

/// A fact about one resolved subject, such as “this handle is not held”.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fact {
    Holds,
    Absent,
    Unknown,
}

/// `Set(Unknown)` loses knowledge, not control flow. Use it only when the
/// successor is confirmed. A later definite write can restore knowledge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Preserve,
    Set(Fact),
}

/// Do not treat dead code as proof that a guard ran.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum Outcome<'a, N, K, T> {
    Guaranteed,
    /// Shortest confirmed path ending with the fact absent. Empty only when
    /// the entry itself violates the requirement before the first operation.
    Bypass(Vec<&'a Edge<N, K, T>>),
    Unreachable,
    Unknown,
}

type Point<'a, N> = (&'a N, Fact);

struct Step<'a, N, K, T> {
    before: Fact,
    edge: &'a Edge<N, K, T>,
}

/// One predecessor per reachable (point, fact) pair. At most three visits
/// per node, regardless of the number of paths or loop iterations.
pub struct Flow<'a, N, K, T> {
    reached: BTreeMap<Point<'a, N>, Option<Step<'a, N, K, T>>>,
    inventory: Inventory,
}

impl<N: Ord, K, T: Ord> ConditionalGraph<N, K, T> {
    /// Apply a deterministic transfer to each confirmed edge for one concrete
    /// target. Describe all successors, including jumps through cleanup. Model
    /// omitted successors with partial inventory, not as confirmed bypasses.
    /// Query multiple uses or exits on the returned analysis.
    pub fn flow_from<'a>(
        &'a self,
        entry: &'a N,
        target: &T,
        initial: Fact,
        effect: impl Fn(&Edge<N, K, T>) -> Effect,
    ) -> Flow<'a, N, K, T> {
        let start = (entry, initial);
        let mut reached = BTreeMap::from([(start, None)]);
        let mut inventory = self.inventory;
        let mut work = VecDeque::from([start]);
        while let Some((point, before)) = work.pop_front() {
            let Some(edges) = self.outgoing.get(point) else {
                continue;
            };
            for edge in edges {
                if !edge.guard.active(target, &mut inventory) {
                    continue;
                }
                let after = match effect(edge) {
                    Effect::Preserve => before,
                    Effect::Set(value) => value,
                };
                let next = (&edge.to, after);
                if let Entry::Vacant(slot) = reached.entry(next) {
                    slot.insert(Some(Step { before, edge }));
                    work.push_back(next);
                }
            }
        }
        Flow { reached, inventory }
    }
}

impl<'a, N: Ord, K, T> Flow<'a, N, K, T> {
    /// Propagate missing control flow and any unknown arrival at this point,
    /// even when another arrival proves a bypass.
    pub fn inventory_at(&self, point: &N) -> Inventory {
        if self.reached.contains_key(&(point, Fact::Unknown)) {
            Inventory::Partial
        } else {
            self.inventory
        }
    }

    /// The fact must hold on every arrival, including repeated loop visits.
    /// A proven bypass survives missing information on other paths.
    pub fn at(&self, point: &N) -> Outcome<'a, N, K, T> {
        let mut cursor = (point, Fact::Absent);
        if self.reached.contains_key(&cursor) {
            let mut path = Vec::new();
            while let Some(Some(step)) = self.reached.get(&cursor) {
                path.push(step.edge);
                cursor = (&step.edge.from, step.before);
            }
            path.reverse();
            return Outcome::Bypass(path);
        }
        if self.inventory_at(point) == Inventory::Partial {
            Outcome::Unknown
        } else if self.reached.contains_key(&(point, Fact::Holds)) {
            Outcome::Guaranteed
        } else {
            Outcome::Unreachable
        }
    }
}
