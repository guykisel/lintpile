//! Two project policies over supplied game build facts. A key missing from
//! the asset table means unresolved, not a known runtime asset.
use std::collections::BTreeMap;

use lintpile_core::{
    condition::{and, not, or, then},
    coverage::Coverage::{self, Covered, Missing, Unknown},
    Location, Rule, RuleMetadata, Severity,
};

pub struct Build {
    pub shipping: bool,
    pub preload: Option<(String, Location)>,
    pub editor_only: BTreeMap<String, Coverage<Location>>,
    pub dialogue: Option<Location>,
    pub subtitles: Coverage<()>,
    pub transcript: Coverage<()>,
}

fn shipping(build: &Build) -> Coverage<()> {
    if build.shipping {
        Covered(())
    } else {
        Missing(())
    }
}

fn preload(build: &Build) -> Coverage<&(String, Location)> {
    build.preload.as_ref().map_or(Missing(()), Covered)
}

pub fn policies() -> [Rule<Build>; 2] {
    let assets = Rule::new(
        RuleMetadata::new(
            "game",
            "game/editor-preload",
            "Editor preload",
            "Ship runtime assets only",
            Severity::Error,
        ),
        |build: &Build, out| {
            let selected = and(shipping, preload);
            let forbidden = then(selected, |facts, ((), (key, site))| {
                match facts.editor_only.get(key) {
                    Some(Covered(declaration)) => Covered((site, declaration)),
                    Some(Missing(())) => Missing(()),
                    Some(Unknown) | None => Unknown,
                }
            });
            if let Some((site, declaration)) = out.matched(forbidden(build)) {
                out.report(site.clone(), "Remove editor preload")
                    .related(declaration.clone(), "Editor-only declaration");
            }
        },
    );
    let dialogue = Rule::new(
        RuleMetadata::new(
            "game",
            "game/dialogue-text",
            "Dialogue text",
            "Provide a text alternative",
            Severity::Warning,
        ),
        |build: &Build, out| {
            let spoken = and(shipping, |b| {
                b.dialogue.as_ref().map_or(Missing(()), Covered)
            });
            let text = or(|b: &Build| b.subtitles, |b| b.transcript);
            if let Some((((), site), ())) = out.matched(and(spoken, not(text))(build)) {
                out.report(site.clone(), "Supply subtitles or a transcript");
            }
        },
    );
    [assets, dialogue]
}

#[cfg(not(test))]
fn main() {
    use lintpile_core::{LintpileConfig, WorkspaceAnalysis};
    let build = Build {
        shipping: true,
        preload: Some(("grid".into(), Location::file("preloads"))),
        editor_only: BTreeMap::from([("grid".into(), Covered(Location::file("assets")))]),
        dialogue: Some(Location::file("intro")),
        subtitles: Missing(()),
        transcript: Missing(()),
    };
    let mut result = WorkspaceAnalysis::default();
    Rule::evaluate_all(
        &policies(),
        &LintpileConfig::default(),
        || Some(&build),
        &mut result,
    );
    for hit in result.diagnostics {
        println!("{}: {}", hit.rule_id, hit.location.path);
    }
}
