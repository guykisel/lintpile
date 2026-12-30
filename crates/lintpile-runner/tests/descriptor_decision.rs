//! Bounded model of the descriptor selection in `Project::unreal`, not OS fault injection.
use lintpile_core::{
    coverage::Coverage::{Covered, Missing, Unknown},
    distinctions::{preserves, Collision},
    graph::{
        flow::{Effect, Fact, Outcome},
        ConditionalGraph, Edge, Guard,
    },
    records::inspect,
    Inventory::{Complete, Partial},
    Location,
};
use std::collections::BTreeMap;

type Entry = Result<&'static str, &'static str>;

#[test]
fn enumeration_error_changes_permission_to_infer_but_not_existence() {
    let game = Ok("Game.uproject");
    let cases = BTreeMap::from([
        ("complete", vec![game]),
        ("interrupted", vec![game, Err("entry")]),
    ]);
    let visible = |entries: &[Entry]| entries.iter().copied().flatten().collect::<Vec<_>>();
    let records = |entries: &[Entry]| {
        let inventory = if entries.iter().any(Result::is_err) {
            Partial
        } else {
            Complete
        };
        inspect(
            &(),
            inventory,
            visible(entries).into_iter().map(|name| ((), name, ())),
            Covered::<_, ()>,
        )
    };
    // A known obligation to withhold inference is not an unknown obligation.
    let may_infer = |entries: &[Entry]| matches!(records(entries).exactly_one(), Covered(_));
    assert_eq!(
        preserves(&cases, Complete, |entries| Some((
            visible(entries),
            may_infer(entries)
        ))),
        Missing(Collision {
            observation: vec!["Game.uproject"],
            first: (&"complete", true),
            second: (&"interrupted", false)
        })
    );
    assert_eq!(
        preserves(&cases, Complete, |entries| Some((
            visible(entries),
            matches!(records(entries).any(), Covered(_))
        ))),
        Covered(())
    );
    assert_eq!(
        preserves(&cases, Complete, |entries| {
            let checked = entries.iter().copied().collect::<Result<Vec<_>, _>>();
            Some((checked, may_infer(entries)))
        }),
        Covered(())
    );
}

#[test]
fn require_a_resolved_binding_at_the_use() {
    let cases = BTreeMap::from([("complete", true), ("interrupted", false)]);
    let graph = ConditionalGraph::new(
        Complete,
        [Edge {
            from: 0,
            to: 1,
            kind: (),
            guard: Guard::ByTarget(BTreeMap::from([("editor", true), ("server", false)])),
            site: Location::file("selection.rs"),
        }],
    );
    let check = |target, binding| {
        preserves(&cases, Complete, |&may_infer| {
            let flow = graph.flow_from(&0, &target, Fact::Absent, |_| Effect::Set(binding));
            matches!(flow.at(&1), Outcome::Guaranteed).then_some(("Game.uproject", may_infer))
        })
    };
    assert!(matches!(check("editor", Fact::Holds), Missing(_)));
    assert_eq!(check("editor", Fact::Unknown), Unknown);
    assert_eq!(check("server", Fact::Holds), Unknown);
    assert_eq!(check("other", Fact::Holds), Unknown);
}
