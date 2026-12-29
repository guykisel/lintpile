//! Native example over resolved project facts, not a C++ matcher. For this
//! target each setting has one process-local slot. A package only needs an
//! edge if the adapter established an effect on its cooked output.

use std::collections::BTreeMap;

use lintpile_core::coverage::compare;
use lintpile_core::first_use::Attribution;
use lintpile_core::{Diagnostic, Inventory, Location, Severity, WorkspaceAnalysis};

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
pub fn check<'a>(
    required: &BTreeMap<Dependency<'a>, Inventory>,
    schedules: &BTreeMap<&str, Vec<(Event<'a>, Location)>>,
    inventory: Inventory,
) -> WorkspaceAnalysis {
    let mut cases = BTreeMap::new();
    for (&name, events) in schedules {
        let mut credits = Attribution::new();
        for (event, at) in events {
            match *event {
                Event::Cached { worker, key } => credits.once((worker, key.setting), key, at),
                Event::Declared(key) => credits.record(key, at),
            }
        }
        cases.insert(name, credits);
    }

    let mut result = WorkspaceAnalysis {
        inventory,
        ..WorkspaceAnalysis::default()
    };
    for (key, &routes) in required {
        let evidence = compare(&cases, inventory, |case| case.coverage(key, routes));
        if evidence.inventory == Inventory::Partial {
            result.inventory = Inventory::Partial;
        }
        if let Some((name, gap)) = evidence.missing {
            let mut hit = Diagnostic::new(
                "studio/shared-read",
                "studio",
                Severity::Warning,
                format!(
                    "{name}: {} uses {} but only {} got the read on worker {}",
                    key.package, key.setting, gap.first_key.package, gap.scope.0
                ),
                gap.used_at.clone(),
            )
            .with_related(gap.first_at.clone(), "initialized the shared setting");
            if let Some((other, site)) = evidence.covered {
                hit = hit.with_related((*site).clone(), format!("tracked in {other}"));
            }
            result.diagnostics.push(hit);
        }
    }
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
    for hit in check(&required, &schedules, Inventory::Complete).diagnostics {
        println!("{}", hit.message);
        for note in hit.related {
            println!("  {}: {}", note.location.path, note.message);
        }
    }
}
