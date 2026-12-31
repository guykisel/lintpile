//! Two adapters for one immutable snapshot. Inputs are already resolved;
//! neither adapter parses files or infers a project's inventory.
use std::collections::{BTreeMap, BTreeSet};

use lintpile_core::{
    coverage::Coverage::{Covered, Missing, Unknown},
    grounded::{derive, Clause, Closure},
    records::{inspect, Records},
    Inventory, LintpileConfig, Location, Rule, RuleMetadata, Severity, WorkspaceAnalysis,
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct State {
    pub room: u8,
    pub open: bool,
    pub key: bool,
}

#[derive(Clone, Copy)]
pub enum Action {
    Walk,
    TakeKey,
    Unlock,
}

pub struct Choice {
    pub from: u8,
    pub to: u8,
    pub action: Action,
}

/// Index each source choice by its line in this one dialogue. Specializing
/// a choice for different incoming states must not overwrite another clause.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Site {
    Entry,
    Manifest(u32),
    Choice { line: u32, before: State },
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Fact {
    Visit(State),
    PickupAsset,
}

/// A separate manifest reader confirms the pickup is present in this build.
/// If unresolved, omit this seed and mark the combined inventory partial.
pub fn pickup_asset(line: u32) -> (Site, Clause<Fact>) {
    (
        Site::Manifest(line),
        Clause {
            requires: BTreeSet::new(),
            establishes: Fact::PickupAsset,
        },
    )
}

/// Independent menu choices. The key is consumed, so it belongs to the
/// state, not the set of persistent facts. Only *reachability* accumulates.
pub fn dialogue(entry: State, choices: &BTreeMap<u32, Choice>) -> BTreeMap<Site, Clause<Fact>> {
    let mut clauses = BTreeMap::from([(
        Site::Entry,
        Clause {
            requires: BTreeSet::new(),
            establishes: Fact::Visit(entry),
        },
    )]);
    for (&line, choice) in choices {
        for open in [false, true] {
            for key in [false, true] {
                let before = State {
                    room: choice.from,
                    open,
                    key,
                };
                let mut after = State {
                    room: choice.to,
                    ..before
                };
                let mut requires = BTreeSet::from([Fact::Visit(before)]);
                match choice.action {
                    Action::Walk => (),
                    Action::TakeKey => {
                        requires.insert(Fact::PickupAsset);
                        after.key = true;
                    }
                    Action::Unlock if !key => continue,
                    Action::Unlock => {
                        after.open = true;
                        after.key = false;
                    }
                }
                clauses.insert(
                    Site::Choice { line, before },
                    Clause {
                        requires,
                        establishes: Fact::Visit(after),
                    },
                );
            }
        }
    }
    clauses
}

/// Can the player show a key at the open gate? Ask for a proof of the
/// returned state to get the route, not a route to a different visit.
pub fn response(paths: &Closure<'_, Site, Fact>, room: u8) -> Records<State, (), ()> {
    inspect(
        &room,
        paths.inventory(),
        paths.facts().filter_map(|&fact| match fact {
            Fact::Visit(s) => Some((s.room, s, s)),
            Fact::PickupAsset => None,
        }),
        |s| {
            if s.open && s.key {
                Covered(())
            } else {
                Missing(())
            }
        },
    )
}

/// One deterministic build target. Source inputs and installed tools are
/// seeds. Each recipe needs every listed artifact and tool. Different lines
/// producing the same output are alternatives, not ordered overrides.
pub struct Build<'a> {
    pub lines: BTreeMap<u32, Clause<&'a str>>,
    pub inventory: Inventory,
    pub required: BTreeMap<&'a str, Location>,
}

pub fn check(build: &Build<'_>) -> WorkspaceAnalysis {
    let rule = Rule::new(
        RuleMetadata::new(
            "studio",
            "studio/unbuildable",
            "Unbuildable output",
            "Require a rooted recipe for each release output",
            Severity::Warning,
        ),
        |plan: &Build<'_>, out| {
            let products = derive(&plan.lines, plan.inventory);
            if products.inventory() == Inventory::Partial {
                out.incomplete();
            }
            for (name, site) in &plan.required {
                match products.proof(name) {
                    Covered(_) => (),
                    Missing(()) => {
                        out.report(site.clone(), format!("No grounded recipe for {name}"));
                    }
                    Unknown => out.incomplete(),
                }
            }
        },
    );
    let mut result = WorkspaceAnalysis::default();
    rule.evaluate(&LintpileConfig::default(), || Some(build), &mut result);
    result
}

#[cfg(not(test))]
fn main() {
    let entry = State {
        room: 0,
        open: false,
        key: true,
    };
    let choices = BTreeMap::from([
        (
            2,
            Choice {
                from: 0,
                to: 1,
                action: Action::Unlock,
            },
        ),
        (
            3,
            Choice {
                from: 1,
                to: 1,
                action: Action::TakeKey,
            },
        ),
    ]);
    let mut clauses = dialogue(entry, &choices);
    clauses.extend([pickup_asset(7)]);
    let paths = derive(&clauses, Inventory::Complete);
    if let Covered(hit) = response(&paths, 1).active() {
        println!("Response via {:?}", paths.proof(&Fact::Visit(hit.id)));
    }
    let build = Build {
        lines: BTreeMap::from([
            (
                1,
                Clause {
                    requires: BTreeSet::new(),
                    establishes: "source",
                },
            ),
            (
                2,
                Clause {
                    requires: BTreeSet::from(["source", "compiler"]),
                    establishes: "shader",
                },
            ),
        ]),
        inventory: Inventory::Complete,
        required: BTreeMap::from([("shader", Location::file("release.toml"))]),
    };
    for diagnostic in check(&build).diagnostics {
        println!("{}", diagnostic.message);
    }
}
