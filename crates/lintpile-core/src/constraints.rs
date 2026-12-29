//! Joint feasibility of integer difference constraints on one resolved case.
//! Unlike comparing concrete cases, this finds values without enumerating them.
use std::collections::BTreeMap;

use crate::{coverage::Coverage, Inventory};

/// An inclusive bound. `Difference` means `left - right <= limit`.
/// Use one unit and distinct identities for distinct quantities.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound<K> {
    Minimum(K, i64),
    Maximum(K, i64),
    Difference { left: K, right: K, limit: i64 },
}

/// A negative cycle in traversal order. The cited declarations alone
/// contradict one another. They need not be the shortest explanation.
#[derive(Debug, PartialEq, Eq)]
pub struct Conflict<'a, E> {
    pub first: &'a E,
    pub rest: Vec<&'a E>,
}

struct Edge<'a, E> {
    from: usize,
    to: usize,
    weight: i128,
    evidence: &'a E,
}

/// Find one assignment satisfying **all** supplied bounds, or prove none exists.
/// Variables range over mathematical integers, not wrapping machine values.
/// The assignment is not a prediction, an optimum or proof of uniqueness.
///
/// `Partial` means additional conjuncts may be missing: they cannot repair a
/// contradiction, but they can invalidate an assignment. Never pool mutually
/// exclusive alternatives. Use small groups: O(V E) relaxation time, O(V + E)
/// space for V quantities and E bounds. Supply bounds in stable source order.
///
/// ```
/// use lintpile_core::{constraints::{solve, Bound::*}, coverage::Coverage, Inventory};
/// let bounds = [
///     (Minimum("start", 5), "entry"),
///     (Maximum("end", 9), "exit"),
///     (Difference { left: "start", right: "end", limit: -5 }, "duration"),
/// ];
/// assert!(matches!(solve(&bounds, Inventory::Complete), Coverage::Missing(_)));
/// ```
pub fn solve<K: Ord, E>(
    bounds: &[(Bound<K>, E)],
    inventory: Inventory,
) -> Coverage<BTreeMap<&K, i128>, Conflict<'_, E>> {
    // Node zero is a shared origin. An edge u -> v of weight w says v <= u + w.
    let mut ids = BTreeMap::new();
    let mut id = |key| {
        let next = ids.len() + 1;
        *ids.entry(key).or_insert(next)
    };
    let edges: Vec<_> = bounds
        .iter()
        .map(|(bound, evidence)| {
            let (from, to, weight) = match bound {
                Bound::Minimum(k, n) => (id(k), 0, -i128::from(*n)),
                Bound::Maximum(k, n) => (0, id(k), i128::from(*n)),
                Bound::Difference { left, right, limit } => {
                    (id(right), id(left), i128::from(*limit))
                }
            };
            Edge {
                from,
                to,
                weight,
                evidence,
            }
        })
        .collect();
    let count = ids.len() + 1;
    // Bellman-Ford from an implicit source reaching every component. Read
    // only the preceding pass: even with a negative cycle, a path has at most
    // count edges of magnitude <= 2^63, so its sum fits i128 on <=64-bit hosts.
    let mut distance = vec![0; count];
    let mut previous = vec![None; count];
    let mut before = distance.clone();
    for pass in 0..count {
        before.copy_from_slice(&distance);
        let mut changed = None;
        for edge in &edges {
            let candidate = before[edge.from] + edge.weight;
            if candidate < distance[edge.to] {
                distance[edge.to] = candidate;
                previous[edge.to] = Some(edge);
                changed = Some(edge.to);
            }
        }
        if let Some(node) = changed {
            if pass == count - 1 {
                return cycle(&previous, node).map_or(Coverage::Unknown, Coverage::Missing);
            }
        } else {
            break;
        }
    }
    if inventory == Inventory::Partial {
        return Coverage::Unknown;
    }
    Coverage::Covered(
        ids.into_iter()
            .map(|(key, index)| (key, distance[index] - distance[0]))
            .collect(),
    )
}

fn cycle<'a, E>(previous: &[Option<&Edge<'a, E>>], mut node: usize) -> Option<Conflict<'a, E>> {
    // The last improvement may be downstream. Walk past any acyclic prefix.
    for _ in previous {
        node = previous[node]?.from;
    }
    let first = previous[node]?;
    let mut rest = Vec::new();
    let mut cursor = first.from;
    while cursor != node {
        let edge = previous[cursor]?;
        rest.push(edge.evidence);
        cursor = edge.from;
    }
    rest.reverse();
    Some(Conflict {
        first: first.evidence,
        rest,
    })
}
