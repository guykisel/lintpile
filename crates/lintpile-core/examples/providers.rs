//! One level per pass. Each line is a unique marker name; `start` is required.
//! An empty line is malformed, not evidence of a missing start marker.
use std::collections::BTreeMap;

use lintpile_core::{
    provider::Provider, Inventory, LintpileConfig, Location, Rule, RuleMetadata, Severity,
    SourceSlice, WorkspaceAnalysis,
};

struct Level<'pass, 'src> {
    markers: &'pass Provider<'src, Vec<SourceSlice<'src>>>,
    index: Provider<'pass, BTreeMap<&'src str, Vec<SourceSlice<'src>>>>,
}

fn policies<'pass, 'src>() -> [Rule<Level<'pass, 'src>>; 2] {
    let start = Rule::new(
        RuleMetadata::new(
            "level",
            "level/start",
            "Missing start",
            "Require a spawn point",
            Severity::Error,
        ),
        |level: &Level, out| {
            let Some(markers) = out.request(level.markers) else {
                return;
            };
            if markers.inventory == Inventory::Complete
                && !markers.value.iter().any(|m| m.text() == "start")
            {
                out.report(Location::file("level"), "Add a start marker");
            }
        },
    );
    let duplicates = Rule::new(
        RuleMetadata::new(
            "level",
            "level/duplicate",
            "Ambiguous marker",
            "Keep marker names unique",
            Severity::Warning,
        ),
        |level: &Level, out| {
            let Some(index) = out.request(&level.index) else {
                return;
            };
            let site = |marker: SourceSlice| Location::file("level").with_span(marker.span(), None);
            for group in index.value.values() {
                if let [first, others @ ..] = group.as_slice() {
                    for other in others {
                        out.report(site(*other), "Duplicate marker")
                            .related(site(*first), "First declaration");
                    }
                }
            }
        },
    );
    [start, duplicates]
}

pub fn analyze<'src>(
    config: &LintpileConfig,
    source: impl FnOnce() -> Option<&'src str>,
    on_index: impl FnOnce(),
) -> WorkspaceAnalysis {
    let markers = Provider::new(|inputs| {
        let mut names = Vec::new();
        for line in SourceSlice::new(source()?).lines() {
            if line.text().is_empty() {
                inputs.incomplete();
            } else {
                names.push(line);
            }
        }
        Some(names)
    });
    let index = Provider::new(|inputs| {
        let facts = inputs.request(&markers)?;
        on_index();
        let mut groups = BTreeMap::new();
        for &marker in &facts.value {
            groups
                .entry(marker.text())
                .or_insert_with(Vec::new)
                .push(marker);
        }
        Some(groups)
    });
    let level = Level {
        markers: &markers,
        index,
    };
    let mut output = WorkspaceAnalysis::default();
    Rule::evaluate_all(&policies(), config, || Some(&level), &mut output);
    output
}

#[cfg(not(test))]
fn main() {
    let output = analyze(&LintpileConfig::default(), || Some("dock\ndock\n"), || {});
    for hit in output.diagnostics {
        println!("{}: {}", hit.rule_id, hit.message);
    }
}
