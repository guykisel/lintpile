//! Native example over resolved project facts, not a C++ matcher. For this
//! target each setting has one process-local slot. A package only needs an
//! edge if the adapter established an effect on its cooked output.

use std::collections::BTreeMap;

use lintpile_core::coverage::compare;
use lintpile_core::first_use::Attribution;
use lintpile_core::{
    Inventory, LintpileConfig, Location, Rule, RuleContext, RuleMetadata, Severity,
    WorkspaceAnalysis,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Dependency<'a> {
    pub package: &'a str,
    pub setting: &'a str,
}

pub enum Event<'a> {
    Cached { worker: u32, key: Dependency<'a> },
    Declared(Dependency<'a>),
}

/// One snapshot, target and output kind. Cases can change read order and
/// worker placement, not which dependencies are required. Include priming
/// reads, even those unrelated to the outputs under review.
pub struct Plan<'a> {
    pub required: BTreeMap<Dependency<'a>, Inventory>,
    pub schedules: BTreeMap<&'a str, Vec<(Event<'a>, Location)>>,
    pub inventory: Inventory,
}

pub fn shared_read_rule<'a>() -> Rule<Plan<'a>> {
    Rule::new(
        RuleMetadata::new(
            "studio",
            "studio/shared-read",
            "Shared setting read",
            "Check each package gets its own dependency",
            Severity::Warning,
        ),
        inspect,
    )
}

fn inspect(plan: &Plan<'_>, out: &mut RuleContext<'_>) {
    if plan.inventory == Inventory::Partial {
        out.incomplete();
    }
    let mut cases = BTreeMap::new();
    for (&name, events) in &plan.schedules {
        let mut credits = Attribution::new();
        for (event, at) in events {
            match *event {
                Event::Cached { worker, key } => credits.once((worker, key.setting), key, at),
                Event::Declared(key) => credits.record(key, at),
            }
        }
        cases.insert(name, credits);
    }

    for (key, &routes) in &plan.required {
        let evidence = compare(&cases, plan.inventory, |case| case.coverage(key, routes));
        if evidence.inventory == Inventory::Partial {
            out.incomplete();
        }
        if let Some((name, gap)) = evidence.missing {
            let mut hit = out.report(
                gap.used_at.clone(),
                format!(
                    "{name}: {} uses {} but only {} got the read on worker {}",
                    key.package, key.setting, gap.first_key.package, gap.scope.0
                ),
            );
            hit.related(gap.first_at.clone(), "initialized the shared setting");
            if let Some((other, site)) = evidence.covered {
                hit.related((*site).clone(), format!("tracked in {other}"));
            }
        }
    }
}

pub fn check(plan: &Plan<'_>) -> WorkspaceAnalysis {
    let mut result = WorkspaceAnalysis::default();
    shared_read_rule().evaluate(&LintpileConfig::default(), || Some(plan), &mut result);
    result
}

#[cfg(not(test))]
fn main() {
    let key = Dependency {
        package: "Forest",
        setting: "Quality",
    };
    let jobs = |worker| {
        vec![
            (
                Event::Cached {
                    worker: 1,
                    key: Dependency {
                        package: "Town",
                        ..key
                    },
                },
                Location::file("Town.cpp"),
            ),
            (Event::Cached { worker, key }, Location::file("Forest.cpp")),
        ]
    };
    let schedules = BTreeMap::from([("combined", jobs(1)), ("split", jobs(2))]);
    let required = BTreeMap::from([(key, Inventory::Complete)]);
    let plan = Plan {
        required,
        schedules,
        inventory: Inventory::Complete,
    };
    for hit in check(&plan).diagnostics {
        println!("{}", hit.message);
        for note in hit.related {
            println!("  {}: {}", note.location.path, note.message);
        }
    }
}
