#[path = "../examples/conditional_paths.rs"]
mod policies;

use lintpile_core::coverage::Coverage;
use lintpile_core::graph::{ConditionalGraph, Edge, Guard, Witness};
use lintpile_core::{Inventory, Location, Span};
use policies::{check, Build, Graph, Kind};

fn link(
    from: &'static str,
    to: &'static str,
    kind: Kind,
    guard: Guard<Build>,
    at: usize,
) -> Edge<&'static str, Kind, Build> {
    Edge {
        from,
        to,
        kind,
        guard,
        site: Location::file(from).with_span(Span::new(at, at + 1), None),
    }
}

fn only(build: Build) -> Guard<Build> {
    Guard::ByTarget(
        [
            (Build::Shipping, build == Build::Shipping),
            (Build::Editor, build == Build::Editor),
        ]
        .into(),
    )
}

#[test]
fn reject_an_impossible_shortcut_before_selecting_the_witness() {
    let edges = [
        link("Game", "Shared", Kind::Runtime, only(Build::Editor), 1),
        link(
            "Shared",
            "UnrealEd",
            Kind::Runtime,
            only(Build::Shipping),
            2,
        ),
        link("Menu", "Icon", Kind::Hard, Guard::Always, 3),
        link("Icon", "World", Kind::Soft, Guard::Always, 4),
    ];
    let graph = Graph::new(Inventory::Complete, edges);
    assert_eq!(check(&graph).diagnostics.len(), 0);
    for target in [Build::Shipping, Build::Editor] {
        let paths = graph.paths_from(&"Game", &target, |_| true);
        assert_eq!(paths.witness(&"UnrealEd"), Coverage::Missing(()));
    }
    let graph = Graph::new(
        Inventory::Complete,
        [
            link("Game", "Shared", Kind::Runtime, only(Build::Editor), 1),
            link(
                "Shared",
                "UnrealEd",
                Kind::Runtime,
                only(Build::Shipping),
                2,
            ),
            link("Game", "Bridge", Kind::Runtime, Guard::Always, 3),
            link("Bridge", "Shared", Kind::Runtime, only(Build::Shipping), 4),
            link("Menu", "Icon", Kind::Hard, Guard::Always, 5),
            link("Icon", "World", Kind::Soft, Guard::Always, 6),
            link("Icon", "World", Kind::Hard, only(Build::Editor), 7),
            link("Icon", "World", Kind::Hard, only(Build::Shipping), 8),
        ],
    );
    let result = check(&graph);
    assert_eq!(result.inventory, Inventory::Complete);
    let hits: Vec<_> = result
        .diagnostics
        .iter()
        .map(|d| {
            let sites: Vec<_> = std::iter::once(&d.location)
                .chain(d.related.iter().map(|r| &r.location))
                .map(|site| (site.path.as_str(), site.span.unwrap().start))
                .collect();
            (d.rule_id.as_str(), sites)
        })
        .collect();
    assert_eq!(
        hits,
        [
            (
                "studio/editor-link",
                vec![("Game", 3), ("Bridge", 4), ("Shared", 2)]
            ),
            ("studio/menu-load", vec![("Menu", 5), ("Icon", 8)]),
        ]
    );
}

#[test]
fn unknowns_are_not_edges_or_clean_results() {
    let graph = Graph::new(
        Inventory::Complete,
        [
            link(
                "Game",
                "UnrealEd",
                Kind::Runtime,
                Guard::ByTarget([(Build::Editor, true)].into()),
                0,
            ),
            link("Menu", "World", Kind::Hard, Guard::Always, 1),
            link(
                "Menu",
                "Audio",
                Kind::Soft,
                Guard::ByTarget(std::collections::BTreeMap::new()),
                2,
            ),
        ],
    );
    let result = check(&graph);
    assert_eq!(result.inventory, Inventory::Partial);
    assert_eq!(result.diagnostics.len(), 1);
    assert_eq!(result.diagnostics[0].rule_id, "studio/menu-load");
    let game = graph.paths_from(&"Game", &Build::Shipping, |_| true);
    assert_eq!(game.witness(&"UnrealEd"), Coverage::Unknown);
    let hard = graph.paths_from(&"Menu", &Build::Shipping, |k| *k == Kind::Hard);
    assert_eq!(hard.inventory(), Inventory::Complete);
    assert_eq!(hard.witness(&"Audio"), Coverage::Missing(()));
    let partial = Graph::new(
        Inventory::Partial,
        [link("Game", "Shared", Kind::Runtime, Guard::Always, 1)],
    );
    let paths = partial.paths_from(&"Game", &Build::Shipping, |_| true);
    assert!(matches!(
        paths.witness(&"Shared"),
        Coverage::Covered(Witness { .. })
    ));
    assert_eq!(paths.witness(&"UnrealEd"), Coverage::Unknown);
}

#[test]
fn cycle_and_diamond_ties_do_not_depend_on_discovery_order() {
    for reverse in [false, true] {
        let mut edges = [
            link("A", "C", Kind::Hard, Guard::Always, 0),
            link("C", "D", Kind::Hard, Guard::Always, 1),
            link("A", "B", Kind::Hard, Guard::Always, 5),
            link("A", "B", Kind::Hard, Guard::Always, 2),
            link("B", "D", Kind::Hard, Guard::Always, 3),
            link("D", "A", Kind::Hard, Guard::Always, 4),
        ];
        if reverse {
            edges.reverse();
        }
        let graph = Graph::new(Inventory::Complete, edges);
        let incoming = graph.paths_to(&"A", &Build::Shipping, |_| true);
        for source in ["A", "B", "C", "D", "E"] {
            let forward = graph.paths_from(&source, &Build::Shipping, |_| true);
            assert_eq!(incoming.witness(&source), forward.witness(&"A"));
        }
        let paths = graph.paths_from(&"A", &Build::Shipping, |_| true);
        assert_eq!(
            paths
                .tree_edges()
                .map(|edge| (edge.from, edge.to))
                .collect::<Vec<_>>(),
            [("D", "A"), ("A", "B"), ("A", "C"), ("B", "D")]
        );
        let Coverage::Covered(Witness { first, rest }) = paths.witness(&"A") else {
            panic!("missing cycle");
        };
        assert_eq!(first.site.span, Some(Span::new(2, 3)));
        assert_eq!(rest.iter().map(|e| e.to).collect::<Vec<_>>(), ["D", "A"]);
    }
}

#[test]
fn cargo_units_and_feature_sets_are_independent_dimensions() {
    let game = ("game", "target");
    let editor = ("editor", "target");
    let normal = ("shared", "target");
    let host = ("shared", "host");
    let base = ("windows", false);
    let tools = ("windows", true);
    let graph = ConditionalGraph::new(
        Inventory::Complete,
        [
            (game, normal, Guard::Always),
            (host, editor, Guard::Always),
            (
                normal,
                editor,
                Guard::ByTarget([(base, false), (tools, true)].into()),
            ),
        ]
        .map(|(from, to, guard)| Edge {
            from,
            to,
            guard,
            kind: (),
            site: Location::file("Cargo.toml"),
        }),
    );
    let cases = [("base", base), ("tools", tools)].into();
    let result = lintpile_core::coverage::compare(&cases, Inventory::Complete, |target| {
        graph.paths_from(&game, target, |()| true).witness(&editor)
    });
    assert_eq!(result.inventory, Inventory::Complete);
    assert_eq!(result.missing, Some((&"base", ())));
    let (case, path) = result.covered.unwrap();
    assert_eq!(*case, "tools");
    assert_eq!(path.first.to, normal);
    assert_eq!(path.rest[0].to, editor);
}

#[test]
fn resolved_assembly_guids_keep_same_named_providers_apart() {
    // Both intermediates have display name Shared. Identity comes from the adapter.
    let [game, shared_a, shared_b, editor] = [1_u128, 2, 3, 4];
    let edges = [
        (game, shared_a, Guard::Always),
        (shared_b, editor, Guard::Always),
        (shared_a, shared_b, Guard::Always),
        (
            game,
            editor,
            Guard::ByTarget([(Build::Editor, true)].into()),
        ),
        (game, game, Guard::Always),
    ]
    .map(|(from, to, guard)| Edge {
        from,
        to,
        guard,
        kind: Kind::Runtime,
        site: Location::file("Game.asmdef"),
    });
    let graph = ConditionalGraph::new(Inventory::Complete, edges);
    let shipping = graph.paths_from(&game, &Build::Shipping, |_| true);
    assert_eq!(shipping.inventory(), Inventory::Partial);
    let Coverage::Covered(Witness { first, rest }) = shipping.witness(&editor) else {
        panic!("missing known route");
    };
    assert_eq!(
        (first.to, rest[0].to, rest[1].to),
        (shared_a, shared_b, editor)
    );
    assert!(
        matches!(shipping.witness(&game), Coverage::Covered(Witness { rest, .. }) if rest.is_empty())
    );
    let reverse = graph.paths_to(&editor, &Build::Shipping, |_| true);
    assert_eq!(reverse.inventory(), Inventory::Partial);
    assert_eq!(reverse.witness(&game), shipping.witness(&editor));
    assert_eq!(reverse.witness(&editor), Coverage::Unknown);
    let tools = graph.paths_from(&game, &Build::Editor, |_| true);
    assert!(
        matches!(tools.witness(&editor), Coverage::Covered(Witness { rest, .. }) if rest.is_empty())
    );
}

#[test]
fn one_reverse_search_explains_multiple_asset_roots_in_dependency_order() {
    for inventory in [Inventory::Complete, Inventory::Partial] {
        let graph = Graph::new(
            inventory,
            [
                link("Menu", "World", Kind::Hard, only(Build::Editor), 0),
                link("Menu", "World", Kind::Soft, Guard::Always, 1),
                link("Menu", "Icon", Kind::Hard, Guard::Always, 2),
                link("Map", "Icon", Kind::Hard, Guard::Always, 3),
                link("Icon", "World", Kind::Hard, Guard::Always, 4),
                link(
                    "Other",
                    "World",
                    Kind::Soft,
                    Guard::ByTarget(std::collections::BTreeMap::new()),
                    5,
                ),
            ],
        );
        let paths = graph.paths_to(&"World", &Build::Shipping, |kind| *kind == Kind::Hard);
        assert_eq!(paths.inventory(), inventory);
        assert_eq!(
            paths.reached().copied().collect::<Vec<_>>(),
            ["Icon", "Map", "Menu"]
        );
        for source in ["Menu", "Map"] {
            let Coverage::Covered(path) = paths.witness(&source) else {
                panic!()
            };
            assert_eq!((path.first.from, path.first.to), (source, "Icon"));
            assert_eq!(path.rest.len(), 1);
            assert_eq!((path.rest[0].from, path.rest[0].to), ("Icon", "World"));
        }
        assert_eq!(
            paths.witness(&"Other"),
            match inventory {
                Inventory::Complete => Coverage::Missing(()),
                Inventory::Partial => Coverage::Unknown,
            }
        );
    }
}
