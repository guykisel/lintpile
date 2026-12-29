#[path = "../examples/control_flow.rs"]
mod policies;

use lintpile_core::{
    graph::{
        flow::{Effect, Fact, Outcome},
        ConditionalGraph, Edge, Guard,
    },
    Inventory::{Complete, Partial},
    Location, Span,
};
use policies::{
    check,
    Op::{self, *},
    Routine,
};

fn step(from: u8, to: u8, kind: Op, offset: usize) -> Edge<u8, Op, ()> {
    Edge {
        from,
        to,
        kind,
        guard: Guard::Always,
        site: Location::file("routine").with_span(Span::new(offset, offset + 1), None),
    }
}

fn effect(edge: &Edge<u8, Op, ()>) -> Effect {
    match edge.kind {
        Validate => Effect::Set(Fact::Holds),
        Rewrite => Effect::Set(Fact::Absent),
        Opaque => Effect::Set(Fact::Unknown),
        Other | Acquire | Release => Effect::Preserve,
    }
}

#[test]
fn compare_every_two_point_graph_with_bounded_execution() {
    // Four potential edges, each absent or carrying one of four operations.
    // Six point/fact pairs: a shortest distinguishing walk needs at most five steps.
    for mut code in 0..625 {
        let mut edges = Vec::new();
        for (a, b) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            if let Some(op) = [Other, Validate, Rewrite, Opaque].get(code % 5) {
                edges.push(step(a, b, *op, edges.len()));
            }
            code /= 5;
        }
        for initial in [Fact::Absent, Fact::Holds, Fact::Unknown] {
            compare(&edges, initial);
        }
    }
}

fn compare(edges: &[Edge<u8, Op, ()>], initial: Fact) {
    let graph = ConditionalGraph::new(
        Complete,
        edges
            .iter()
            .enumerate()
            .map(|(i, e)| step(e.from, e.to, e.kind, i)),
    );
    let flow = graph.flow_from(&0, &(), initial, effect);
    // Execute all walks, including repeats. The most recent non-neutral
    // operation determines the result independently of the transfer callback.
    let mut walks = vec![(0, Vec::new())];
    let mut reached = Vec::new();
    for _ in 0..=5 {
        let mut next = Vec::new();
        for (node, path) in walks {
            reached.push((node, last(&path, initial), path.len()));
            for edge in edges.iter().filter(|e| e.from == node) {
                let mut extended = path.clone();
                extended.push(edge.kind);
                next.push((edge.to, extended));
            }
        }
        walks = next;
    }
    for node in [0, 1] {
        let shortest = |fact| {
            reached
                .iter()
                .filter(|&&(n, f, _)| n == node && f == fact)
                .map(|t| t.2)
                .min()
        };
        let actual = flow.at(&node);
        let length = match &actual {
            Outcome::Bypass(path) => Some(path.len()),
            Outcome::Guaranteed | Outcome::Unknown | Outcome::Unreachable => None,
        };
        assert_eq!(
            length,
            shortest(Fact::Absent),
            "{edges:?} {initial:?} {node}"
        );
        if let Outcome::Bypass(path) = actual {
            let mut at = 0;
            for edge in &path {
                assert_eq!(edge.from, at);
                at = edge.to;
            }
            assert_eq!(at, node);
            assert_eq!(
                last(&path.iter().map(|e| e.kind).collect::<Vec<_>>(), initial),
                Fact::Absent
            );
        } else if shortest(Fact::Unknown).is_some() {
            assert_eq!(actual, Outcome::Unknown);
        } else if shortest(Fact::Holds).is_some() {
            assert_eq!(actual, Outcome::Guaranteed);
        } else {
            assert_eq!(actual, Outcome::Unreachable);
        }
        assert_eq!(
            flow.inventory_at(&node),
            if shortest(Fact::Unknown).is_some() {
                Partial
            } else {
                Complete
            }
        );
    }
}

fn last(path: &[Op], initial: Fact) -> Fact {
    match path.iter().rev().find(|&&op| op != Other) {
        Some(Validate) => Fact::Holds,
        Some(Rewrite) => Fact::Absent,
        Some(Opaque) => Fact::Unknown,
        Some(Acquire | Release | Other) | None => initial,
    }
}

#[test]
fn guarded_parallel_bypasses_keep_the_confirmed_site_and_missing_scope() {
    let mut disabled = step(0, 1, Rewrite, 1);
    disabled.guard = Guard::ByTarget([((), false)].into());
    let mut unknown = step(0, 1, Rewrite, 2);
    unknown.guard = Guard::ByTarget(std::collections::BTreeMap::new());
    let graph = ConditionalGraph::new(
        Complete,
        [
            step(0, 1, Rewrite, 9),
            disabled,
            unknown,
            step(0, 1, Rewrite, 4),
            step(1, 2, Validate, 10),
        ],
    );
    let flow = graph.flow_from(&0, &(), Fact::Holds, effect);
    let Outcome::Bypass(path) = flow.at(&1) else {
        panic!()
    };
    assert_eq!(path[0].site.span, Some(Span::new(4, 5)));
    assert_eq!(flow.inventory_at(&1), Partial);
    assert_eq!(flow.at(&2), Outcome::Unknown);
    assert_eq!(flow.at(&3), Outcome::Unknown);
    let partial = ConditionalGraph::new(Partial, [step(0, 1, Validate, 1)]);
    assert_eq!(
        partial.flow_from(&0, &(), Fact::Absent, effect).at(&1),
        Outcome::Unknown
    );
}

#[test]
fn branch_local_validation_and_cleanup_are_independent() {
    for rewrite in [false, true] {
        for release in [false, true] {
            let edges = [
                step(0, 1, Acquire, 1),
                step(1, 2, Validate, 2),
                step(1, 3, Validate, 3),
                step(2, 4, Other, 4),
                step(3, 4, if rewrite { Rewrite } else { Other }, 5),
                step(4, 5, Release, 6),
                step(1, 6, if release { Release } else { Other }, 7),
                step(0, 7, Other, 8),
            ];
            let routine = Routine {
                graph: ConditionalGraph::new(Complete, edges),
                entry: 0,
                uses: vec![(4, Location::file("apply"))],
                exits: vec![
                    (5, Location::file("normal")),
                    (6, Location::file("early")),
                    (7, Location::file("failed-acquire")),
                ],
            };
            let result = check(&routine);
            assert_eq!(result.inventory, Complete);
            let mut expected = Vec::new();
            if rewrite {
                expected.push(("studio/packet", "apply", vec![1, 3, 5]));
            }
            if !release {
                expected.push(("studio/target", "early", vec![1, 7]));
            }
            let actual: Vec<_> = result
                .diagnostics
                .iter()
                .map(|d| {
                    (
                        d.rule_id.as_str(),
                        d.location.path.as_str(),
                        d.related
                            .iter()
                            .map(|r| r.location.span.unwrap().start)
                            .collect::<Vec<_>>(),
                    )
                })
                .collect();
            assert_eq!(actual, expected);
        }
    }
}

#[test]
fn the_same_immutable_choice_controls_acquisition_and_release() {
    let edges = [
        (0, 1, true, Acquire),
        (0, 1, false, Other),
        (1, 2, true, Release),
        (1, 2, false, Other),
    ]
    .map(|(from, to, choice, kind)| Edge {
        from,
        to,
        kind,
        site: Location::file("branch"),
        guard: Guard::ByTarget([(choice, true), (!choice, false)].into()),
    });
    let graph = ConditionalGraph::new(Complete, edges);
    for choice in [true, false] {
        let flow = graph.flow_from(&0, &choice, Fact::Holds, |e| match e.kind {
            Acquire => Effect::Set(Fact::Absent),
            Release => Effect::Set(Fact::Holds),
            Validate | Rewrite | Other => Effect::Preserve,
            Opaque => Effect::Set(Fact::Unknown),
        });
        assert_eq!(flow.at(&2), Outcome::Guaranteed);
    }
}

#[test]
fn no_clean_result_from_uncertain_paths_but_a_recheck_recovers() {
    let graph = ConditionalGraph::new(
        Complete,
        [
            step(0, 1, Opaque, 1),
            step(1, 2, Validate, 2),
            step(1, 3, Other, 3),
            step(0, 3, Other, 4),
        ],
    );
    let flow = graph.flow_from(&0, &(), Fact::Absent, effect);
    assert_eq!(flow.at(&1), Outcome::Unknown);
    assert_eq!(flow.at(&2), Outcome::Guaranteed);
    assert_eq!(flow.inventory_at(&2), Complete);
    let result = check(&Routine {
        graph,
        entry: 0,
        uses: vec![(3, Location::file("apply"))],
        exits: vec![],
    });
    assert_eq!(result.inventory, Partial);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(
        result.diagnostics[0].related[0].location.span,
        Some(Span::new(4, 5))
    );
}
