//! Two independent project policies over supplied game authoring facts.
use lintpile_core::{
    constraints::{
        solve,
        Bound::{Difference, Maximum, Minimum},
    },
    coverage::Coverage,
    Inventory, LintpileConfig, Location, Rule, RuleMetadata, Severity, WorkspaceAnalysis,
};

pub struct Clip {
    pub earliest: (i64, Location),
    pub latest: (i64, Location),
    pub spacing: Location,
}

pub struct Drop {
    pub upper: &'static str,
    pub lower: &'static str,
    pub site: Location,
}

pub fn check(clip: &Clip, drops: &[Drop], inventory: Inventory) -> WorkspaceAnalysis {
    let config = LintpileConfig::default();
    let mut result = WorkspaceAnalysis::default();
    let timing = Rule::new(
        RuleMetadata::new(
            "studio",
            "studio/anticipation",
            "Anticipation",
            "Allow twelve frames before impact",
            Severity::Error,
        ),
        |clip: &Clip, out| {
            let bounds = [
                (Minimum("start", clip.earliest.0), &clip.earliest.1),
                (Maximum("impact", clip.latest.0), &clip.latest.1),
                (
                    Difference {
                        left: "start",
                        right: "impact",
                        limit: -12,
                    },
                    &clip.spacing,
                ),
            ];
            match solve(&bounds, Inventory::Complete) {
                Coverage::Covered(_) => (),
                Coverage::Unknown => out.incomplete(),
                Coverage::Missing(_) => {
                    out.report(
                        clip.spacing.clone(),
                        "No room for twelve frames of anticipation",
                    )
                    .related(clip.earliest.1.clone(), "Earliest start")
                    .related(clip.latest.1.clone(), "Latest impact");
                }
            }
        },
    );
    timing.evaluate(&config, || Some(clip), &mut result);

    // A gravity-fed water network needs a strict descent along every channel.
    let drainage = Rule::new(
        RuleMetadata::new(
            "studio",
            "studio/drainage",
            "Drainage",
            "Require downhill channels",
            Severity::Error,
        ),
        |(drops, inventory): &(&[Drop], Inventory), out| {
            if *inventory == Inventory::Partial {
                out.incomplete();
            }
            let bounds: Vec<_> = drops
                .iter()
                .map(|d| {
                    (
                        Difference {
                            left: d.lower,
                            right: d.upper,
                            limit: -1,
                        },
                        d,
                    )
                })
                .collect();
            match solve(&bounds, *inventory) {
                Coverage::Covered(_) => (),
                Coverage::Unknown => out.incomplete(),
                Coverage::Missing(cycle) => {
                    let mut hit = out.report(
                        cycle.first.site.clone(),
                        "These channels cannot all flow downhill",
                    );
                    for d in cycle.rest {
                        hit.related(
                            d.site.clone(),
                            format!("{} must be below {}", d.lower, d.upper),
                        );
                    }
                }
            }
        },
    );
    drainage.evaluate(&config, || Some((drops, inventory)), &mut result);
    result
}

#[cfg(not(test))]
fn main() {
    let clip = Clip {
        earliest: (4, Location::file("start")),
        latest: (15, Location::file("impact")),
        spacing: Location::file("timing"),
    };
    let drops = [("a", "b"), ("b", "a")].map(|(upper, lower)| Drop {
        upper,
        lower,
        site: Location::file(upper),
    });
    for hit in check(&clip, &drops, Inventory::Complete).diagnostics {
        println!("{}: {}", hit.rule_id, hit.message);
    }
}
