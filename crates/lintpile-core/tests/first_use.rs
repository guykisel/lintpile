use std::collections::BTreeMap;

use lintpile_core::coverage::Coverage::{Covered, Missing, Unknown};
use lintpile_core::first_use::{Attribution, Diverted};
use lintpile_core::{
    Inventory::{Complete, Partial},
    Location,
};

#[path = "../examples/worker_reads.rs"]
mod worker_reads;
use worker_reads::{check, Dependency, Event, Plan};

#[test]
fn report_a_diverted_read_with_both_sites_and_a_legal_contrast() {
    let forest = Dependency {
        package: "Forest",
        setting: "Quality",
    };
    let town = Dependency {
        package: "Town",
        ..forest
    };
    let read = |key, site: &str| (Event::Cached { worker: 1, key }, Location::file(site));
    let mut plan = Plan {
        required: BTreeMap::from([(forest, Complete)]),
        schedules: BTreeMap::from([("fixed", vec![read(forest, "first"), read(town, "second")])]),
        inventory: Complete,
    };
    let fixed = check(&plan);
    assert_eq!(fixed.inventory, Complete);
    assert_eq!(fixed.diagnostics.len(), 0);
    plan.schedules
        .insert("reverse", vec![read(town, "prime"), read(forest, "use")]);
    plan.inventory = Partial;
    let result = check(&plan);
    assert_eq!(result.inventory, Partial);
    assert_eq!(result.diagnostics.len(), 1);
    let hit = &result.diagnostics[0];
    assert_eq!(hit.rule_id, "studio/shared-read");
    assert_eq!(hit.location, Location::file("use"));
    assert_eq!(hit.related[0].location, Location::file("prime"));
    assert_eq!(hit.related[1].location, Location::file("first"));
    assert!(hit.message.contains("reverse"));
    assert_eq!(hit.related[1].message, "tracked in fixed");

    plan.inventory = Complete;
    plan.required.insert(forest, Partial);
    let open = check(&plan);
    assert_eq!(open.inventory, Partial);
    assert_eq!(open.diagnostics.len(), 0);
    plan.required.insert(forest, Complete);
    plan.schedules
        .entry("reverse")
        .or_default()
        .push((Event::Declared(forest), Location::file("schema")));
    let repaired = check(&plan);
    assert_eq!(repaired.inventory, Complete);
    assert_eq!(repaired.diagnostics.len(), 0);
}

#[test]
fn key_scope_and_reset_are_independent() {
    let mut trace = Attribution::new();
    let key = ("b", "mobile", "size", "payload");
    let first = ("a", "mobile", "size", "payload");
    let slot = (1, "mobile", "size");
    trace.once(slot, first, 1);
    trace.once(slot, first, 2);
    trace.once(slot, key, 3);
    trace.once(slot, key, 4);
    trace.once((1, "pc", "size"), ("b", "pc", "size", "payload"), 5);
    trace.once(
        (1, "mobile", "color"),
        ("b", "mobile", "color", "payload"),
        6,
    );
    trace.record(("b", "mobile", "size", "index"), 7);
    assert_eq!(trace.coverage(&first, Complete), Covered(&1));
    assert_eq!(
        trace.coverage(&key, Complete),
        Missing(&Diverted {
            scope: slot,
            first_key: first,
            first_at: 1,
            used_at: 3,
        })
    );
    assert_eq!(trace.coverage(&key, Partial), Unknown);
    trace.invalidate(slot);
    trace.once(slot, key, 8);
    assert_eq!(trace.coverage(&key, Complete), Unknown);
    trace.reset(&slot);
    trace.once(slot, key, 9);
    assert_eq!(trace.coverage(&key, Partial), Covered(&9));
    assert_eq!(trace.coverage(&first, Complete), Covered(&1));
    assert_eq!(
        trace.coverage(&("c", "mobile", "size", "payload"), Complete),
        Unknown
    );
}

#[test]
fn per_job_depfiles_match_independent_prefix_search() {
    // A batch indexer reads a shared sidecar once per process. Enumerate every
    // assignment of three depfiles to three workers and every explicit repair.
    for assignment in 0..27 {
        let workers = [assignment % 3, assignment / 3 % 3, assignment / 9];
        for repairs in 0..8 {
            let mut batch = Attribution::new();
            for (job, worker) in workers.into_iter().enumerate() {
                let entry = (job, "palette.bin");
                if repairs & (1 << job) != 0 {
                    batch.record(entry, "explicit");
                }
                batch.once(worker, entry, "sidecar");
            }
            for (job, worker) in workers.into_iter().enumerate() {
                let got = batch.coverage(&(job, "palette.bin"), Complete);
                let prior = workers[..job].iter().position(|&w| w == worker);
                if repairs & (1 << job) != 0 {
                    assert_eq!(got, Covered(&"explicit"));
                } else if let Some(first) = prior {
                    assert_eq!(
                        got,
                        Missing(&Diverted {
                            scope: worker,
                            first_key: (first, "palette.bin"),
                            first_at: "sidecar",
                            used_at: "sidecar",
                        })
                    );
                } else {
                    assert_eq!(got, Covered(&"sidecar"));
                }
            }
        }
    }
}

#[test]
fn a_separate_declaration_does_not_skip_initialization_or_cross_slots() {
    let mut trace = Attribution::new();
    trace.record("A", 1);
    trace.once("x", "A", 2);
    trace.once("x", "B", 3);
    trace.invalidate("y");
    trace.once("y", "C", 4);
    trace.once("x", "C", 5);
    assert_eq!(trace.coverage(&"A", Complete), Covered(&1));
    assert!(matches!(trace.coverage(&"B", Complete), Missing(gap) if gap.first_at == 2));
    assert_eq!(trace.coverage(&"C", Complete), Unknown);
    trace.record("C", 6);
    assert_eq!(trace.coverage(&"C", Complete), Covered(&6));
}
