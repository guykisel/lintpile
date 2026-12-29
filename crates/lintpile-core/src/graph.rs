//! Explain reachability for one concrete configuration, without taking the
//! union of mutually exclusive builds. Supply resolved node identities and
//! evaluated edge occurrences, not names or unevaluated condition strings.
use std::collections::{btree_map::Entry, BTreeMap, VecDeque};

use crate::{Inventory, Location};

/// Activation evidence for one occurrence. Omitted configurations are unknown,
/// not inactive. Use `Always` only for genuinely unconditional edges.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Guard<T> {
    Always,
    ByTarget(BTreeMap<T, bool>),
}

/// Keep parallel occurrences: a later one may be the only active declaration.
#[derive(Debug, PartialEq, Eq)]
pub struct Edge<N, K, T> {
    pub from: N,
    pub to: N,
    pub kind: K,
    pub guard: Guard<T>,
    pub site: Location,
}

/// One snapshot, with explicit coverage for missing records or unresolved identities.
pub struct ConditionalGraph<N, K, T> {
    outgoing: BTreeMap<N, Vec<Edge<N, K, T>>>,
    inventory: Inventory,
}

impl<N: Ord + Clone, K: Ord, T: Ord> ConditionalGraph<N, K, T> {
    /// Index once. Break equal-length ties by destination, kind, source site
    /// and guard, independently of input order.
    pub fn new(inventory: Inventory, edges: impl IntoIterator<Item = Edge<N, K, T>>) -> Self {
        let mut outgoing = BTreeMap::<N, Vec<_>>::new();
        for edge in edges {
            outgoing.entry(edge.from.clone()).or_default().push(edge);
        }
        for edges in outgoing.values_mut() {
            edges.sort_unstable_by(|a, b| {
                (&a.to, &a.kind)
                    .cmp(&(&b.to, &b.kind))
                    .then_with(|| site_key(&a.site).cmp(&site_key(&b.site)))
                    .then_with(|| a.guard.cmp(&b.guard))
            });
        }
        Self {
            outgoing,
            inventory,
        }
    }

    /// Search once for all destinations. `target` must identify a complete
    /// configuration, including features. Distinct build units within that
    /// configuration must still have distinct node identities.
    pub fn paths_from<'a>(
        &'a self,
        root: &'a N,
        target: &'a T,
        include: impl Fn(&K) -> bool,
    ) -> Paths<'a, N, K, T> {
        let mut paths = Paths {
            root,
            target,
            previous: BTreeMap::new(),
            inventory: self.inventory,
        };
        let mut queue = VecDeque::from([root]);
        while let Some(node) = queue.pop_front() {
            let Some(edges) = self.outgoing.get(node) else {
                continue;
            };
            for edge in edges {
                if !include(&edge.kind) {
                    continue;
                }
                if let Guard::ByTarget(values) = &edge.guard {
                    match values.get(target) {
                        Some(true) => {}
                        Some(false) => continue,
                        None => {
                            paths.inventory = Inventory::Partial;
                            continue;
                        }
                    }
                }
                if let Entry::Vacant(slot) = paths.previous.entry(&edge.to) {
                    slot.insert(edge);
                    // A return to the root proves a cycle but never expands it twice.
                    if &edge.to != root {
                        queue.push_back(&edge.to);
                    }
                }
            }
        }
        paths
    }
}

fn site_key(site: &Location) -> impl Ord + '_ {
    (
        site.path.as_str(),
        site.span.map(|s| (s.start, s.end)),
        site.line_col.map(|p| (p.line, p.column)),
    )
}

/// A breadth-first predecessor tree of confirmed occurrences, not all paths.
pub struct Paths<'a, N, K, T> {
    root: &'a N,
    target: &'a T,
    previous: BTreeMap<&'a N, &'a Edge<N, K, T>>,
    inventory: Inventory,
}

/// A known path is shortest among confirmed edges. With partial coverage an
/// even shorter path may exist. Only complete coverage can prove absence.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum Witness<'a, N, K, T> {
    Known {
        first: &'a Edge<N, K, T>,
        rest: Vec<&'a Edge<N, K, T>>,
    },
    Unreachable,
    Unknown,
}

impl<'a, N: Ord, K, T> Paths<'a, N, K, T> {
    pub fn target(&self) -> &T {
        self.target
    }

    /// Propagate partial coverage even when another path is proven.
    pub fn inventory(&self) -> Inventory {
        self.inventory
    }

    /// Nonempty paths only. Query the root itself for a shortest cycle through it.
    pub fn witness(&self, destination: &N) -> Witness<'a, N, K, T> {
        let Some(&last) = self.previous.get(destination) else {
            return match self.inventory {
                Inventory::Complete => Witness::Unreachable,
                Inventory::Partial => Witness::Unknown,
            };
        };
        let mut edge = last;
        let mut rest = Vec::new();
        while &edge.from != self.root {
            // Even a cycle through the root uses each predecessor at most once.
            debug_assert!(rest.len() < self.previous.len());
            rest.push(edge);
            edge = self.previous[&edge.from];
        }
        rest.reverse();
        Witness::Known { first: edge, rest }
    }
}
