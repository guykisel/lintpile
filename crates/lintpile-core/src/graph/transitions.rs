//! Minimum simultaneous changes along a route through one finite release model.
//! Each coordinate is a component visible to the same reader population.
//! A move declares **atomic visibility**, not just one server operation.
use super::{ConditionalGraph, Edge, Guard};
use crate::{coverage::Coverage, Inventory, Location};
use std::collections::{BTreeMap, BTreeSet};

/// Supply every permitted version combination and directed move for one
/// target. Include invalid combinations with the offending reference as
/// evidence. Use Unknown for unverified compatibility, Partial for omitted
/// versions or moves. Omission must not manufacture a lower bound.
pub struct Model<V, E, const N: usize> {
    pub states: BTreeMap<[V; N], Coverage<(), E>>,
    pub moves: BTreeMap<([V; N], [V; N]), Location>,
    pub inventory: Inventory,
}

/// Even allowing unknown states, this cap cannot reach the goal. Every
/// permitted move leaving the reachable set either exceeds the cap or
/// enters a blocked state. Look up the move's declaration in the model.
#[derive(Debug)]
pub struct Frontier<'a, S, E> {
    pub cap: usize,
    pub reachable: BTreeSet<S>,
    pub blocked: BTreeMap<S, &'a E>,
}

#[derive(Debug)]
pub struct Route<'a, S, E> {
    pub width: usize,
    /// One attaining route including both endpoints, not all safe orders.
    pub states: Vec<S>,
    /// Absent only when the endpoints coincide (width zero).
    pub narrower: Option<Frontier<'a, S, E>>,
}

const MAX_EVIDENCE: usize = 128;

impl<V: Copy + Ord, E, const N: usize> Model<V, E, N> {
    /// Require a known-good start. Search at most 32 components, 256 states
    /// and 4096 declared moves. Limit each explanation to 128 total state
    /// entries (route, reachable set, blocked destinations). Invalid inputs,
    /// exceeded bounds or uncertainty that can change the answer yield Unknown.
    pub fn minimum(
        &self,
        start: [V; N],
        goal: [V; N],
    ) -> Coverage<Route<'_, [V; N], E>, Frontier<'_, [V; N], E>> {
        if self.inventory != Inventory::Complete
            || N > 32
            || self.states.len() > 256
            || self.moves.len() > 4096
            || !matches!(self.states.get(&start), Some(Coverage::Covered(())))
            || !self.states.contains_key(&goal)
        {
            return Coverage::Unknown;
        }
        let mut edges = Vec::new();
        let mut refused = Vec::new();
        for (&(from, to), site) in &self.moves {
            if !self.states.contains_key(&from) || !self.states.contains_key(&to) {
                return Coverage::Unknown;
            }
            let width = from.iter().zip(&to).filter(|(a, b)| a != b).count();
            let known = match &self.states[&to] {
                Coverage::Missing(site) => {
                    refused.push((from, to, width, site));
                    continue;
                }
                Coverage::Covered(()) => true,
                Coverage::Unknown => false,
            };
            edges.push(Edge {
                from,
                to,
                kind: (width, known),
                guard: Guard::Always,
                site: site.clone(),
            });
        }
        if start == goal {
            return Coverage::Covered(Route {
                width: 0,
                states: vec![start],
                narrower: None,
            });
        }
        // Keep unknown destinations only in the optimistic graph. Known
        // incompatibilities never participate; they explain the frontier.
        let graph: ConditionalGraph<_, _, ()> = ConditionalGraph::new(Inventory::Complete, edges);
        let mut route = None;
        for cap in 1..=N {
            let paths = graph.paths_from(&start, &(), |(width, known)| *known && *width <= cap);
            if let Coverage::Covered(w) = paths.witness(&goal) {
                let mut states = vec![start, w.first.to];
                states.extend(w.rest.into_iter().map(|e| e.to));
                route = Some((cap, states));
                break;
            }
        }
        // Only one lower cap needs checking: smaller caps remove edges.
        let cap = route.as_ref().map_or(N, |(width, _)| width - 1);
        let possible = graph.paths_from(&start, &(), |(width, _)| *width <= cap);
        if possible.previous.contains_key(&goal) {
            return Coverage::Unknown;
        }
        let reachable: BTreeSet<_> = possible
            .previous
            .keys()
            .copied()
            .copied()
            .chain([start])
            .collect();
        let mut blocked = BTreeMap::new();
        for (from, to, width, evidence) in refused {
            if width <= cap && reachable.contains(&from) {
                blocked.insert(to, evidence);
            }
        }
        if reachable.len() + blocked.len() + route.as_ref().map_or(0, |(_, states)| states.len())
            > MAX_EVIDENCE
        {
            return Coverage::Unknown;
        }
        let frontier = Frontier {
            cap,
            reachable,
            blocked,
        };
        match route {
            Some((width, states)) => Coverage::Covered(Route {
                width,
                states,
                narrower: Some(frontier),
            }),
            None => Coverage::Missing(frontier),
        }
    }
}
