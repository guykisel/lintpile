//! Two project policies over a supplied dependency snapshot. No build script execution.
use lintpile_core::coverage::Coverage;
use lintpile_core::graph::{ConditionalGraph, Paths, Witness};
use lintpile_core::{
    Inventory, LintpileConfig, Rule, RuleContext, RuleMetadata, Severity, WorkspaceAnalysis,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Build {
    Editor,
    Shipping,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Runtime,
    Hard,
    Soft,
}

pub type Graph = ConditionalGraph<&'static str, Kind, Build>;

fn forbid(
    paths: &Paths<'_, &'static str, Kind, Build>,
    other: &'static str,
    out: &mut RuleContext<'_>,
) {
    if paths.inventory() == Inventory::Partial {
        out.incomplete();
    }
    if let Coverage::Covered(Witness { first, rest }) = paths.witness(&other) {
        let destination = rest.last().copied().unwrap_or(first).to;
        let mut hit = out.report(
            first.site.clone(),
            format!(
                "{:?}: {} reaches {destination} via {}",
                paths.target(),
                first.from,
                first.to
            ),
        );
        for step in rest {
            hit.related(step.site.clone(), format!("{} → {}", step.from, step.to));
        }
    }
}

pub fn check(graph: &Graph) -> WorkspaceAnalysis {
    let rules = [
        Rule::new(
            RuleMetadata::new(
                "studio",
                "studio/editor-link",
                "Editor dependency",
                "Keep editor modules out of runtime",
                Severity::Error,
            ),
            |graph: &Graph, out| {
                let paths =
                    graph.paths_from(&"Game", &Build::Shipping, |kind| *kind == Kind::Runtime);
                forbid(&paths, "UnrealEd", out);
            },
        ),
        Rule::new(
            RuleMetadata::new(
                "studio",
                "studio/menu-load",
                "Menu load",
                "Avoid hard references from the menu to the world",
                Severity::Warning,
            ),
            |graph: &Graph, out| {
                let paths = graph.paths_to(&"World", &Build::Shipping, |kind| *kind == Kind::Hard);
                forbid(&paths, "Menu", out);
            },
        ),
    ];
    let mut result = WorkspaceAnalysis::default();
    Rule::evaluate_all(
        &rules,
        &LintpileConfig::default(),
        || Some(graph),
        &mut result,
    );
    result
}

#[cfg(not(test))]
fn main() {
    use lintpile_core::{
        graph::{Edge, Guard},
        Location,
    };
    let edges = [
        ("Game", "Shared", Kind::Runtime, Guard::Always),
        (
            "Shared",
            "UnrealEd",
            Kind::Runtime,
            Guard::ByTarget([(Build::Editor, true), (Build::Shipping, false)].into()),
        ),
        ("Menu", "Icon", Kind::Hard, Guard::Always),
        ("Icon", "World", Kind::Hard, Guard::Always),
        ("Menu", "World", Kind::Soft, Guard::Always),
    ]
    .map(|(from, to, kind, guard)| Edge {
        from,
        to,
        kind,
        guard,
        site: Location::file(from),
    });
    for hit in check(&Graph::new(Inventory::Complete, edges)).diagnostics {
        println!("{}: {}", hit.rule_id, hit.message);
    }
}
