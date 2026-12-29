//! A resolved routine with one packet and one non-reentrant render target.
//! Split edges by outcome: Validate means success, Acquire means ownership.
use lintpile_core::{
    graph::{
        flow::{Effect, Fact, Flow, Outcome},
        ConditionalGraph,
    },
    Inventory, LintpileConfig, Location, Rule, RuleContext, RuleMetadata, Severity,
    WorkspaceAnalysis,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Op {
    Validate,
    Rewrite,
    Acquire,
    Release,
    Other,
    Opaque,
}

pub struct Routine {
    pub graph: ConditionalGraph<u8, Op, ()>,
    pub entry: u8,
    pub uses: Vec<(u8, Location)>,
    pub exits: Vec<(u8, Location)>,
}

fn require(
    flow: &Flow<'_, u8, Op, ()>,
    points: &[(u8, Location)],
    message: &str,
    out: &mut RuleContext<'_>,
) {
    for (point, site) in points {
        if flow.inventory_at(point) == Inventory::Partial {
            out.incomplete();
        }
        if let Outcome::Bypass(path) = flow.at(point) {
            let mut hit = out.report(site.clone(), message);
            for step in path {
                hit.related(step.site.clone(), format!("{:?} on bypass", step.kind));
            }
        }
    }
}

pub fn check(routine: &Routine) -> WorkspaceAnalysis {
    let rules = [
        Rule::new(
            RuleMetadata::new(
                "studio",
                "studio/packet",
                "Packet",
                "Validate before applying a packet",
                Severity::Error,
            ),
            |r: &Routine, out| {
                let valid =
                    r.graph
                        .flow_from(&r.entry, &(), Fact::Absent, |edge| match edge.kind {
                            Op::Validate => Effect::Set(Fact::Holds),
                            Op::Rewrite => Effect::Set(Fact::Absent),
                            Op::Opaque => Effect::Set(Fact::Unknown),
                            Op::Acquire | Op::Release | Op::Other => Effect::Preserve,
                        });
                require(
                    &valid,
                    &r.uses,
                    "Packet can reach this use without validation",
                    out,
                );
            },
        ),
        Rule::new(
            RuleMetadata::new(
                "studio",
                "studio/target",
                "Render target",
                "Return the render target on every exit",
                Severity::Error,
            ),
            |r: &Routine, out| {
                let free = r
                    .graph
                    .flow_from(&r.entry, &(), Fact::Holds, |edge| match edge.kind {
                        Op::Acquire => Effect::Set(Fact::Absent),
                        Op::Release => Effect::Set(Fact::Holds),
                        Op::Opaque => Effect::Set(Fact::Unknown),
                        Op::Validate | Op::Rewrite | Op::Other => Effect::Preserve,
                    });
                require(&free, &r.exits, "Exit can retain the render target", out);
            },
        ),
    ];
    let mut result = WorkspaceAnalysis::default();
    Rule::evaluate_all(
        &rules,
        &LintpileConfig::default(),
        || Some(routine),
        &mut result,
    );
    result
}

#[cfg(not(test))]
fn main() {
    use lintpile_core::graph::{Edge, Guard};
    let edges = [
        (0, 1, Op::Acquire),
        (1, 2, Op::Validate),
        (2, 3, Op::Rewrite),
        (3, 4, Op::Release),
        (1, 5, Op::Other),
        (1, 6, Op::Opaque),
    ]
    .map(|(from, to, kind)| Edge {
        from,
        to,
        kind,
        guard: Guard::Always,
        site: Location::file(format!("step-{to}")),
    });
    let routine = Routine {
        graph: ConditionalGraph::new(Inventory::Complete, edges),
        entry: 0,
        uses: vec![(3, Location::file("apply"))],
        exits: vec![
            (4, Location::file("normal")),
            (5, Location::file("early")),
            (6, Location::file("unknown")),
        ],
    };
    let result = check(&routine);
    for hit in result.diagnostics {
        println!("{} at {}: {}", hit.rule_id, hit.location.path, hit.message);
    }
    println!("Coverage: {:?}", result.inventory);
}
