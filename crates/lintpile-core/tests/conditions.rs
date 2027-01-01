#[path = "../examples/conditions.rs"]
mod example;

use std::{cell::Cell, collections::BTreeMap, ptr};

use example::{policies, Build};
use lintpile_core::{
    condition::{and, not, or, then},
    coverage::Coverage::{Covered, Missing, Unknown},
    Inventory::{Complete, Partial},
    LintpileConfig, Location, Rule, RuleSeverityOverride, Span, WorkspaceAnalysis,
};

#[test]
fn independent_checks_stop_only_on_decisive_evidence() {
    let left = [Covered(1), Missing(2), Unknown];
    let right = [Covered(3), Missing(4), Unknown];
    let both = [
        [Covered((1, 3)), Missing(4), Unknown],
        [Missing(2); 3],
        [Unknown, Missing(4), Unknown],
    ];
    let either = [
        [Covered(1); 3],
        [Covered(3), Missing(2), Unknown],
        [Covered(3), Unknown, Unknown],
    ];
    let calls = Cell::new(0);
    let second = |(_, j): (usize, usize)| {
        calls.set(calls.get() + 1);
        right[j]
    };
    let first = |(i, _): (usize, usize)| left[i];
    let conjunction = and(first, second);
    let alternative = or(first, second);
    for i in 0..3 {
        for j in 0..3 {
            assert_eq!(conjunction((i, j)), both[i][j]);
            assert_eq!(calls.replace(0), usize::from(i != 1));
            assert_eq!(alternative((i, j)), either[i][j]);
            assert_eq!(calls.replace(0), usize::from(i != 0));
        }
    }
}

#[test]
fn inversion_and_dependency_keep_distinct_borrowed_witnesses() {
    let source = "é key key";
    let key = &source[7..];
    let exempt = |input| match input {
        0 => Covered(key),
        1 => Missing(&source[..2]),
        _ => Unknown,
    };
    let excluded = not(exempt);
    let Missing(witness) = excluded(0) else {
        panic!()
    };
    assert!(ptr::eq(witness, key));
    assert_eq!(excluded(1), Covered("é"));
    assert_eq!(excluded(2), Unknown);
    let calls = Cell::new(0);
    let follow = then(exempt, |input, name| {
        calls.set(calls.get() + 1);
        assert_eq!(input, 0);
        assert!(ptr::eq(name, key));
        Covered(name.len())
    });
    assert_eq!(follow(0), Covered(3));
    assert_eq!(follow(1), Missing("é"));
    assert_eq!(follow(2), Unknown);
    assert_eq!(calls.get(), 1);
}

fn site(offset: usize) -> Location {
    Location::file("build").with_span(Span::new(offset, offset + 3), None)
}

fn build() -> Build {
    Build {
        shipping: true,
        preload: Some(("grid".into(), site(7))),
        editor_only: BTreeMap::from([("grid".into(), Covered(site(20)))]),
        dialogue: Some(site(32)),
        subtitles: Missing(()),
        transcript: Missing(()),
    }
}

fn evaluate(input: &Build) -> WorkspaceAnalysis {
    let mut result = WorkspaceAnalysis::default();
    Rule::evaluate_all(
        &policies(),
        &LintpileConfig::default(),
        || Some(input),
        &mut result,
    );
    result
}

#[test]
fn game_policies_keep_proven_findings_and_only_final_uncertainty() {
    let mut input = build();
    let result = evaluate(&input);
    assert_eq!(result.inventory, Complete);
    let [asset, dialogue] = result.diagnostics.as_slice() else {
        panic!()
    };
    assert_eq!(asset.rule_id, "game/editor-preload");
    assert_eq!(asset.location, site(7));
    assert_eq!(asset.related[0].location, site(20));
    assert_eq!(dialogue.rule_id, "game/dialogue-text");
    assert_eq!(dialogue.location, site(32));

    input.subtitles = Unknown;
    let partial = evaluate(&input);
    assert_eq!(partial.inventory, Partial);
    assert_eq!(partial.diagnostics, std::slice::from_ref(asset));
    input.transcript = Covered(());
    input.editor_only.insert("grid".into(), Missing(()));
    let quiet = evaluate(&input);
    assert_eq!(quiet.inventory, Complete);
    assert_eq!(quiet.diagnostics.len(), 0);

    input.editor_only.clear();
    input.subtitles = Missing(());
    input.transcript = Missing(());
    let partial = evaluate(&input);
    assert_eq!(partial.inventory, Partial);
    assert_eq!(partial.diagnostics, std::slice::from_ref(dialogue));
    input.shipping = false;
    let dev = evaluate(&input);
    assert_eq!(dev.inventory, Complete);
    assert_eq!(dev.diagnostics.len(), 0);
}

#[test]
fn disabled_conditions_neither_load_nor_mark_partial() {
    let policies = policies();
    let mut cfg = LintpileConfig::default();
    for rule in &policies {
        cfg.rules
            .insert(rule.metadata().id.clone(), RuleSeverityOverride::Off);
    }
    let mut result = WorkspaceAnalysis::default();
    Rule::evaluate_all(
        &policies,
        &cfg,
        || -> Option<Build> { panic!() },
        &mut result,
    );
    cfg.rules.remove("game/editor-preload");
    let mut input = build();
    input.subtitles = Unknown;
    Rule::evaluate_all(&policies, &cfg, || Some(input), &mut result);
    assert_eq!(result.inventory, Complete);
    assert_eq!(result.diagnostics.len(), 1);
}

#[test]
fn reuse_a_condition_without_owning_its_inputs() {
    fn last(s: &str) -> lintpile_core::coverage::Coverage<&str> {
        s.rsplit_once(' ')
            .map_or(Missing(()), |(_, name)| Covered(name))
    }
    let source = String::from("é key key");
    let locate = then(last, |whole, suffix| Covered((whole, suffix)));
    let Covered((whole, suffix)) = locate(source.as_str()) else {
        panic!()
    };
    assert!(ptr::eq(whole, source.as_str()));
    assert!(ptr::eq(suffix, &raw const source[7..]));
    assert_eq!(locate("other name"), Covered(("other name", "name")));
    assert_eq!(locate("empty"), Missing(()));
}
