//! Resolve simultaneous unit demands against exclusive positions. The caller
//! selects one profile. No bundles, shared positions or cross-item constraints.
use std::collections::BTreeMap;

use lintpile_core::{Inventory, Location};
use petgraph::{
    algo::dinics,
    graph::{DiGraph, NodeIndex},
    visit::{Dfs, EdgeRef, VisitMap},
};

/// Key by occurrence, not item name. Repeated descriptions of the same
/// position must resolve to one ID. Partial means additional distinct members
/// may exist, not that confirmed declarations could disappear.
pub struct Pool<K> {
    pub members: BTreeMap<K, Location>,
    pub inventory: Inventory,
}

/// Evidence for a legal pairing or an independent unresolved possibility.
#[derive(Debug, PartialEq, Eq)]
pub enum Fit<E> {
    Confirmed(E),
    Possible(E),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Pair<'a, D, S, E> {
    pub demand: (&'a D, &'a Location),
    pub slot: (&'a S, &'a Location),
    pub fit: Fit<E>,
}

#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome<'a, D, S, E> {
    /// Every demand met using only confirmed edges.
    Assigned(Vec<Pair<'a, D, S, E>>),
    /// More demands than distinct neighbors even allowing every possible
    /// edge. The entire neighborhood is included. Not necessarily minimal.
    Shortage {
        demands: BTreeMap<&'a D, &'a Location>,
        slots: BTreeMap<&'a S, &'a Location>,
    },
    /// Unknown. Confirming the possible edges in this example would suffice;
    /// another assignment might not need those particular edges.
    Conditional(Vec<Pair<'a, D, S, E>>),
    /// Unknown because omitted demands or positions can change the answer.
    Incomplete,
}

type Network = DiGraph<(), usize, usize>;

/// For bounded groups: call `fit` once per pair in key order. Return `None`
/// only for a proven exclusion. Use separate calls for mutually exclusive
/// profiles. Each selected occurrence needs exactly one slot; spares are OK.
pub fn assign<'a, D: Ord, S: Ord, E>(
    demands: &'a Pool<D>,
    slots: &'a Pool<S>,
    mut fit: impl FnMut(&'a D, &'a S) -> Option<Fit<E>>,
) -> Outcome<'a, D, S, E> {
    let mut graph = Network::default();
    let source = graph.add_node(());
    let sink = graph.add_node(());
    let mut positions = Vec::new();
    for slot in &slots.members {
        let node = graph.add_node(());
        graph.add_edge(node, sink, 1);
        positions.push((node, slot));
    }
    let mut requests = Vec::new();
    let mut links = Vec::new();
    for demand in &demands.members {
        let node = graph.add_node(());
        graph.add_edge(source, node, 1);
        requests.push((node, demand));
        for &(position, slot) in &positions {
            if let Some(fit) = fit(demand.0, slot.0) {
                let capacity = usize::from(matches!(fit, Fit::Confirmed(_)));
                let edge = graph.add_edge(node, position, capacity);
                links.push((edge, Pair { demand, slot, fit }));
            }
        }
    }

    // A flow of one through a pairing consumes both endpoint capacities.
    // Only retry a shortfall, allowing all independent unknown edges at once.
    let (known, mut flow) = dinics(&graph, source, sink);
    if known < requests.len() {
        let mut best = known;
        if links.iter().any(|(edge, _)| graph[*edge] == 0) {
            for (edge, _) in &links {
                graph[*edge] = 1;
            }
            (best, flow) = dinics(&graph, source, sink);
        }
        if best < requests.len() {
            if slots.inventory == Inventory::Partial {
                return Outcome::Incomplete;
            }
            let reached = alternating(&graph, source, &flow);
            return Outcome::Shortage {
                demands: requests
                    .into_iter()
                    .filter_map(|(n, d)| reached(n).then_some(d))
                    .collect(),
                slots: positions
                    .into_iter()
                    .filter_map(|(n, s)| reached(n).then_some(s))
                    .collect(),
            };
        }
    }
    if demands.inventory == Inventory::Partial {
        return Outcome::Incomplete;
    }
    let pairs = links
        .into_iter()
        .filter_map(|(edge, pair)| (flow[edge.index()] == 1).then_some(pair))
        .collect();
    if known == demands.members.len() {
        Outcome::Assigned(pairs)
    } else {
        Outcome::Conditional(pairs)
    }
}

// All capacities are now one. Follow unused edges forward and used edges
// backward from unmatched demands. Every reached slot must be matched (or
// the flow could grow), and its owner is reachable. Each reached matched
// demand was entered via its own slot, so no neighbor is omitted.
fn alternating(
    graph: &Network,
    source: NodeIndex<usize>,
    flow: &[usize],
) -> impl Fn(NodeIndex<usize>) -> bool {
    let mut residual = DiGraph::<(), (), usize>::default();
    for _ in graph.node_indices() {
        residual.add_node(());
    }
    for edge in graph.edge_references() {
        let (a, b) = (edge.source(), edge.target());
        if flow[edge.id().index()] == 0 {
            residual.add_edge(a, b, ());
        } else {
            residual.add_edge(b, a, ());
        }
    }
    let mut dfs = Dfs::new(&residual, source);
    while dfs.next(&residual).is_some() {}
    move |node| dfs.discovered.is_visited(&node)
}
