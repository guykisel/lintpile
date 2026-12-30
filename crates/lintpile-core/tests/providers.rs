#[path = "../examples/providers.rs"]
mod example;

use std::{cell::Cell, ptr};

use lintpile_core::{
    provider::Provider,
    Inventory::{Complete, Partial},
    LintpileConfig, Rule, RuleMetadata, RuleSeverityOverride, Severity, Span, WorkspaceAnalysis,
};

fn check(source: Option<&str>, start: bool, duplicate: bool) -> WorkspaceAnalysis {
    let mut config = LintpileConfig::default();
    for (id, enabled) in [("level/start", start), ("level/duplicate", duplicate)] {
        if !enabled {
            config.rules.insert(id.into(), RuleSeverityOverride::Off);
        }
    }
    let reads = Cell::new(0);
    let indexes = Cell::new(0);
    let result = example::analyze(
        &config,
        || {
            reads.set(reads.get() + 1);
            source
        },
        || indexes.set(indexes.get() + 1),
    );
    assert_eq!(reads.get(), usize::from(start || duplicate));
    assert_eq!(indexes.get(), usize::from(duplicate && source.is_some()));
    result
}

#[test]
fn each_enabled_subset_requests_only_its_dependencies() {
    for start in [false, true] {
        for duplicate in [false, true] {
            let result = check(Some("dock\ndock"), start, duplicate);
            assert_eq!(result.inventory, Complete);
            let ids: Vec<_> = result
                .diagnostics
                .iter()
                .map(|d| d.rule_id.as_str())
                .collect();
            let expected: Vec<_> = start
                .then_some("level/start")
                .into_iter()
                .chain(duplicate.then_some("level/duplicate"))
                .collect();
            assert_eq!(ids, expected);
            let missing = check(None, start, duplicate);
            assert_eq!(
                missing.inventory,
                if start || duplicate {
                    Partial
                } else {
                    Complete
                }
            );
            assert_eq!(missing.diagnostics.len(), 0);
        }
    }
}

#[test]
fn partial_rows_support_duplicates_but_not_absence_even_through_an_index() {
    for start in [false, true] {
        let result = check(Some("é\r\n\r\né\n"), start, true);
        assert_eq!(result.inventory, Partial);
        let [hit] = result.diagnostics.as_slice() else {
            panic!()
        };
        assert_eq!(hit.rule_id, "level/duplicate");
        assert_eq!(hit.location.span, Some(Span::new(6, 8)));
        assert_eq!(hit.related[0].location.span, Some(Span::new(0, 2)));
    }
    let missing = check(Some(""), true, true);
    assert_eq!(missing.inventory, Complete);
    assert_eq!(missing.diagnostics.len(), 1);
    assert_eq!(missing.diagnostics[0].rule_id, "level/start");
    let repaired = check(Some("start\né\n"), true, true);
    assert_eq!(repaired.inventory, Complete);
    assert_eq!(repaired.diagnostics.len(), 0);
}

fn metadata() -> RuleMetadata {
    RuleMetadata::new(
        "test",
        "test/provider",
        "Test",
        "Check facts",
        Severity::Warning,
    )
}

#[test]
fn cached_failure_and_fallback_propagate_to_each_requester() {
    let loads = Cell::new(0);
    let unavailable = Provider::new(|_| {
        loads.set(loads.get() + 1);
        None::<usize>
    });
    let fallback = Provider::new(|inputs| {
        assert!(inputs.request(&unavailable).is_none());
        Some(42)
    });
    let rule = Rule::new(metadata(), |facts: &Provider<i32>, out| {
        let fact = out.request(facts).unwrap();
        assert_eq!(fact.value, 42);
        assert_eq!(fact.inventory, Partial);
    });
    let missing = Rule::new(metadata(), |facts: &Provider<usize>, out| {
        assert!(out.request(facts).is_none());
    });
    let config = LintpileConfig::default();
    for _ in 0..2 {
        let mut first = WorkspaceAnalysis::default();
        rule.evaluate(&config, || Some(&fallback), &mut first);
        assert_eq!(first.inventory, Partial);
        let mut second = WorkspaceAnalysis::default();
        missing.evaluate(&config, || Some(&unavailable), &mut second);
        assert_eq!(second.inventory, Partial);
    }
    assert_eq!(loads.get(), 1);
}

#[test]
fn sibling_projections_borrow_one_value_without_sharing_gaps() {
    let source = Provider::new(|_| Some(String::from("é key key")));
    let left = Provider::new(|inputs| {
        inputs.incomplete();
        Some(&inputs.request(&source)?.value[7..])
    });
    let right = Provider::new(|inputs| Some(&inputs.request(&source)?.value[7..]));
    let unused = Provider::new(|_| -> Option<usize> { panic!() });
    let joined = Provider::new(|inputs| {
        let a = inputs.request(&left)?;
        let b = inputs.request(&right)?;
        assert_eq!(a.inventory, Partial);
        assert_eq!(b.inventory, Complete);
        assert!(ptr::eq(a.value, b.value));
        if b.value.is_empty() {
            inputs.request(&unused)?;
        }
        Some(b.value)
    });
    let rule = Rule::new(metadata(), |facts: &Provider<&str>, out| {
        let fact = out.request(facts).unwrap();
        assert_eq!(fact.value, "key");
        assert_eq!(fact.inventory, Partial);
    });
    let mut result = WorkspaceAnalysis::default();
    rule.evaluate(&LintpileConfig::default(), || Some(&joined), &mut result);
    assert_eq!(result.inventory, Partial);
}
