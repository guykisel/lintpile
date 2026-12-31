//! Test raw rule decisions separately from report actions and write policy.
use lintpile_core::{Diagnostic, FixSafety, Span, TextEdit};

#[derive(Debug, PartialEq, Eq)]
pub enum Proposal<'a> {
    /// The match exists but has no fix.
    Absent,
    /// Check safety without constraining the edits.
    Kind(FixSafety),
    /// Check safety and every edit in declaration order.
    Exact(FixSafety, &'a [TextEdit]),
}

/// Assert all matches of one rule on one file, in any diagnostic order.
/// Repeat entries to require multiplicity. An empty slice requires no hits.
/// This reads the original proposal even when a report action was withheld.
#[track_caller]
pub fn assert_proposals(
    diagnostics: &[Diagnostic],
    path: &str,
    rule: &str,
    expected: &[(Span, Proposal<'_>)],
) {
    let mut remaining: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.rule_id == rule && d.location.path == path)
        .map(|d| {
            let proposal = d.fix.as_ref().map_or(Proposal::Absent, |fix| {
                Proposal::Exact(fix.safety, &fix.edits)
            });
            (d.location.span, proposal)
        })
        .collect();
    // At a repeated span a kind-only expectation may also fit the only
    // candidate for an exact group. Consume specific expectations first.
    let mut checks: Vec<_> = expected.iter().collect();
    checks.sort_by_key(|(_, proposal)| matches!(proposal, Proposal::Kind(_)));
    let mut missing = Vec::new();
    for (span, wanted) in checks {
        let found = remaining.iter().position(|(actual, proposal)| {
            *actual == Some(*span)
                && match (wanted, proposal) {
                    (Proposal::Kind(kind), Proposal::Exact(safety, _)) => kind == safety,
                    _ => wanted == proposal,
                }
        });
        if let Some(index) = found {
            remaining.swap_remove(index);
        } else {
            missing.push((span, wanted));
        }
    }
    assert!(
        missing.is_empty() && remaining.is_empty(),
        "{path} {rule}: missing proposals: {missing:?}; unexpected matches: {remaining:?}"
    );
}

#[cfg(test)]
mod tests {
    use super::{
        assert_proposals,
        Proposal::{Absent, Exact, Kind},
    };
    use lintpile_core::{
        Diagnostic, Fix,
        FixSafety::{Safe, Unsafe},
        Location, Severity, Span, TextEdit,
    };

    fn hit(span: Span, replacement: &str) -> Diagnostic {
        Diagnostic::new(
            "test/read",
            "test",
            Severity::Warning,
            "read",
            Location::file("hud.rs").with_span(span, None),
        )
        .with_fix(Fix {
            message: String::new(),
            safety: Safe,
            edits: vec![TextEdit {
                span,
                replacement: replacement.into(),
            }],
        })
    }

    #[test]
    fn specific_group_cannot_be_consumed_by_a_broader_expectation() {
        let span = Span::new(2, 3);
        let mut hits = [hit(span, "x"), hit(span, "y")];
        let edits = [TextEdit {
            span,
            replacement: "x".into(),
        }];
        let expected = [(span, Kind(Safe)), (span, Exact(Safe, &edits))];
        assert_proposals(&hits, "hud.rs", "test/read", &expected);
        hits.reverse();
        assert_proposals(&hits, "hud.rs", "test/read", &expected);
    }

    #[test]
    #[should_panic(expected = "Absent")]
    fn skipped_unsafe_edit_is_not_an_absent_proposal() {
        let span = Span::new(2, 3);
        let mut diagnostic = hit(span, "x");
        diagnostic.fix.as_mut().unwrap().safety = Unsafe;
        assert_proposals(&[diagnostic], "hud.rs", "test/read", &[(span, Absent)]);
    }

    #[test]
    #[should_panic(expected = "unexpected matches: [(Some(Span")]
    fn extra_identical_match_cannot_hide_behind_one_expectation() {
        let span = Span::new(2, 3);
        let hits = [hit(span, "x"), hit(span, "x")];
        assert_proposals(&hits, "hud.rs", "test/read", &[(span, Kind(Safe))]);
    }

    #[test]
    #[should_panic(expected = "wrong")]
    fn correct_safety_does_not_excuse_wrong_replacement() {
        let span = Span::new(2, 3);
        let edits = [TextEdit {
            span,
            replacement: "x".into(),
        }];
        assert_proposals(
            &[hit(span, "wrong")],
            "hud.rs",
            "test/read",
            &[(span, Exact(Safe, &edits))],
        );
    }

    #[test]
    #[should_panic(
        expected = "hud.rs test/read: missing proposals: [(Span { start: 2, end: 3 }, Kind(Safe))"
    )]
    fn swapping_safety_between_matches_is_not_a_reordering() {
        let left = Span::new(2, 3);
        let right = Span::new(5, 6);
        let mut hits = [hit(left, "x"), hit(right, "x")];
        hits[0].fix.as_mut().unwrap().safety = Unsafe;
        assert_proposals(
            &hits,
            "hud.rs",
            "test/read",
            &[(left, Kind(Safe)), (right, Kind(Unsafe))],
        );
    }
}
