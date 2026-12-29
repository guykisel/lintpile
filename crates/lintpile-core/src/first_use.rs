//! Project which consumers get an observation when a shared value is read
//! only on first use. No project execution or inference of call order.

use std::collections::{btree_map::Entry, BTreeMap};

use crate::{coverage::Coverage, Inventory};

/// A cache hit for one consumer whose read was credited to another.
#[derive(Debug, PartialEq, Eq)]
pub struct Diverted<S, K, P> {
    pub scope: S,
    pub first_key: K,
    pub first_at: P,
    pub used_at: P,
}

/// One legal schedule, starting with cold caches. `S` identifies the shared
/// storage (e.g. worker, cache slot and platform); `K` is the complete credit
/// key (e.g. job, target, input and result). A consumer that doesn't require
/// the edge can still prime the cache. `P` is caller-owned provenance.
///
/// ```
/// use lintpile_core::{Inventory, coverage::Coverage, first_use::Attribution};
/// let mut batch = Attribution::new();
/// batch.once((1, "palette"), ("a.d", "palette"), 10);
/// batch.once((1, "palette"), ("b.d", "palette"), 20);
/// let key = ("b.d", "palette");
/// assert!(matches!(batch.coverage(&key, Inventory::Complete), Coverage::Missing(_)));
/// batch.record(key, 30); // independent, effective depfile entry
/// assert_eq!(batch.coverage(&key, Inventory::Complete), Coverage::Covered(&30));
/// ```
pub struct Attribution<S, K, P> {
    // Absent means cold; None means the cache history is unknown.
    first: BTreeMap<S, Option<(K, P)>>,
    credits: BTreeMap<K, Coverage<P, Diverted<S, K, P>>>,
}

impl<S, K, P> Default for Attribution<S, K, P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S, K, P> Attribution<S, K, P> {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            first: BTreeMap::new(),
            credits: BTreeMap::new(),
        }
    }
}

impl<S: Ord, K: Ord, P> Attribution<S, K, P> {
    /// Visit every use in execution order, including uses without an output.
    /// Only the first use of this slot since reset earns the observation.
    pub fn once(&mut self, scope: S, key: K, at: P)
    where
        K: Clone,
        P: Clone,
    {
        let route = match self.first.get(&scope) {
            None => {
                self.first.insert(scope, Some((key.clone(), at.clone())));
                Coverage::Covered(at)
            }
            Some(None) => Coverage::Unknown,
            Some(Some((first_key, first_at))) => Coverage::Missing(Diverted {
                scope,
                first_key: first_key.clone(),
                first_at: first_at.clone(),
                used_at: at,
            }),
        };
        self.add(key, route);
    }

    /// An unconditional read or effective alternate declaration. Does not
    /// initialize any cache. Credit lasts for this schedule, even across resets.
    pub fn record(&mut self, key: K, at: P) {
        self.add(key, Coverage::Covered(at));
    }

    fn add(&mut self, key: K, route: Coverage<P, Diverted<S, K, P>>) {
        match self.credits.entry(key) {
            Entry::Vacant(slot) => {
                slot.insert(route);
            }
            Entry::Occupied(mut slot) => {
                let prior = slot.insert(Coverage::Unknown);
                *slot.get_mut() = prior.or(route);
            }
        }
    }

    /// An unknown prior use or possible reset affects future reads of this
    /// slot. If the affected slots are unknown, discard the schedule instead.
    pub fn invalidate(&mut self, scope: S) {
        self.first.insert(scope, None);
    }

    /// The next access is known to initialize this slot again.
    pub fn reset(&mut self, scope: &S) {
        self.first.remove(scope);
    }

    /// Query after projecting the schedule. A miss requires a known use and
    /// complete inspection of all credit routes for this key. Unseen keys are
    /// unknown, not evidence that an output depended on the input.
    pub fn coverage(&self, key: &K, routes: Inventory) -> Coverage<&P, &Diverted<S, K, P>> {
        match self.credits.get(key) {
            Some(Coverage::Covered(at)) => Coverage::Covered(at),
            Some(Coverage::Missing(gap)) if routes == Inventory::Complete => Coverage::Missing(gap),
            _ => Coverage::Unknown,
        }
    }
}
