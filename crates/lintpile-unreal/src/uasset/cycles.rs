//! Package evidence for one revision and one target. Never combine different
//! cooks or infer registry properties from a serialized import.
use lintpile_core::{
    coverage::Coverage,
    graph::{ConditionalGraph, Edge, Witness},
    Inventory,
};

/// Resolved package relationships only, not management or searchable-name edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dependency {
    HeaderImport,
    EditorHardGame,
    EditorOnlyHard,
    EditorSoft,
    CookedHard,
    CookedSoft,
}

/// The editor's game property is not evidence of inclusion in a particular cook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    HeaderImports,
    EditorHard,
    EditorHardGame,
    CookedHard,
}

/// One view of one snapshot. Coverage applies only to the selected view:
/// a complete editor export cannot certify absence in a cook.
pub struct PackageGraph<N>(ConditionalGraph<N, Dependency, ()>);

impl<N: Ord + Clone> PackageGraph<N> {
    /// Supply resolved occurrences. Use partial inventory for missing sources,
    /// unknown properties or an unavailable export, not a complete empty set.
    pub fn new(
        view: View,
        inventory: Inventory,
        edges: impl IntoIterator<Item = Edge<N, Dependency, ()>>,
    ) -> Self {
        let selected = edges.into_iter().filter(|edge| match view {
            View::HeaderImports => edge.kind == Dependency::HeaderImport,
            View::EditorHard => matches!(
                edge.kind,
                Dependency::EditorHardGame | Dependency::EditorOnlyHard
            ),
            View::EditorHardGame => edge.kind == Dependency::EditorHardGame,
            View::CookedHard => edge.kind == Dependency::CookedHard,
        });
        Self(ConditionalGraph::new(inventory, selected))
    }

    /// Find a shortest confirmed nonempty cycle, not necessarily a tour of the group.
    pub fn cycle_through<'a>(&'a self, package: &'a N) -> Coverage<Witness<'a, N, Dependency, ()>> {
        self.0.paths_from(package, &(), |_| true).witness(package)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lintpile_core::{graph::Guard, Location};

    #[test]
    fn hard_cycles_cannot_borrow_a_return_from_another_view() {
        use Dependency::{
            CookedHard, CookedSoft, EditorHardGame, EditorOnlyHard, EditorSoft, HeaderImport,
        };
        let link = |from, to, kind, path| Edge {
            from,
            to,
            kind,
            guard: Guard::Always,
            site: Location::file(path),
        };
        let links = || {
            [
                link("A", "B", HeaderImport, "A.uasset"),
                link("B", "A", HeaderImport, "B.uasset"),
                link("A", "B", EditorHardGame, "editor/a"),
                link("B", "A", EditorSoft, "editor/b"),
                link("A", "B", CookedSoft, "cook/a"),
                link("B", "A", CookedHard, "cook/b"),
            ]
        };
        for view in [View::EditorHard, View::EditorHardGame, View::CookedHard] {
            let graph = PackageGraph::new(view, Inventory::Complete, links());
            assert_eq!(graph.cycle_through(&"A"), Coverage::Missing(()));
            let partial = PackageGraph::new(view, Inventory::Partial, links());
            assert_eq!(partial.cycle_through(&"A"), Coverage::Unknown);
        }
        for (view, kind, site) in [
            (View::EditorHard, EditorOnlyHard, "editor/b"),
            (View::EditorHardGame, EditorHardGame, "editor/b"),
            (View::CookedHard, CookedHard, "cook/a"),
        ] {
            let extra = if view == View::CookedHard {
                link("A", "B", kind, site)
            } else {
                link("B", "A", kind, site)
            };
            let graph =
                PackageGraph::new(view, Inventory::Partial, links().into_iter().chain([extra]));
            let Coverage::Covered(path) = graph.cycle_through(&"A") else {
                panic!()
            };
            assert_eq!((path.first.from, path.first.to), ("A", "B"));
            assert_eq!(path.rest.len(), 1);
            assert_eq!((path.rest[0].from, path.rest[0].to), ("B", "A"));
            assert_eq!(path.rest[0].kind, kind);
            assert_eq!(
                path.first.site.path,
                if view == View::CookedHard {
                    "cook/a"
                } else {
                    "editor/a"
                }
            );
        }
        let game = PackageGraph::new(
            View::EditorHardGame,
            Inventory::Complete,
            links()
                .into_iter()
                .chain([link("B", "A", EditorOnlyHard, "editor/b")]),
        );
        assert_eq!(game.cycle_through(&"A"), Coverage::Missing(()));
    }
}
