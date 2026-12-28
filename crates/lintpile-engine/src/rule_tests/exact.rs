//! Optional whole-fixture expectations, scoped to explicitly selected IDs.
use super::{BTreeMap, RuleTestFailure, RuleTestReport, Utf8Path};
use lintpile_core::Diagnostic;

pub(super) const MARKER: &str = "lintpile-exact:";

pub(super) fn directive(line: &str) -> Option<&str> {
    let comment = ["//", "#", "--", "/*"]
        .iter()
        .find_map(|p| line.trim_start().strip_prefix(p))?;
    let body = comment.trim_start().strip_prefix(MARKER)?;
    Some(body.split("*/").next().unwrap_or(body))
}

type Range = (usize, usize);

#[derive(Default)]
struct Spans {
    expected: Vec<Range>,
    actual: Vec<Option<Range>>,
}

#[derive(Default)]
pub(super) struct Exact {
    rules: BTreeMap<String, Spans>,
    malformed: Vec<usize>,
}

impl Exact {
    pub(super) fn is_empty(&self) -> bool {
        self.rules.is_empty() && self.malformed.is_empty()
    }

    pub(super) fn add(
        &mut self,
        annotation: usize,
        body: &str,
        target: Option<(&str, usize)>,
    ) -> Option<String> {
        let Some((id, spans)) = parse(body, target) else {
            self.malformed.push(annotation);
            return None;
        };
        self.rules
            .entry(id.clone())
            .or_default()
            .expected
            .extend(spans);
        Some(id)
    }

    pub(super) fn record(&mut self, path: &Utf8Path, diag: &Diagnostic) {
        if let Some(rule) = self.rules.get_mut(&diag.rule_id) {
            rule.actual.push(
                diag.location
                    .span
                    .filter(|_| diag.location.path == path)
                    .map(|s| (s.start, s.end)),
            );
        }
    }

    pub(super) fn verify(
        self,
        path: &Utf8Path,
        report: &mut RuleTestReport,
    ) -> super::BTreeSet<String> {
        let mut verified = super::BTreeSet::new();
        for line in self.malformed {
            report.failures.push(RuleTestFailure {
                mismatch: None,
                fixture: path.to_owned(),
                line: Some(line),
                message: "Invalid lintpile-exact: expected an ID and UTF-8 byte ranges on the next target line (e.g. 0..7 9..16)".into(),
            });
        }
        for (id, mut spans) in self.rules {
            spans.expected.sort_unstable();
            spans.actual.sort_unstable();
            if spans
                .expected
                .iter()
                .copied()
                .map(Some)
                .eq(spans.actual.iter().copied())
            {
                verified.insert(id);
            } else {
                report.failures.push(RuleTestFailure {
                    mismatch: None,
                    fixture: path.to_owned(),
                    line: None,
                    message: format!(
                        "{id}: expected exact fixture byte spans {:?}, got {:?}",
                        spans.expected, spans.actual
                    ),
                });
            }
        }
        verified
    }
}

fn parse(body: &str, target: Option<(&str, usize)>) -> Option<(String, Vec<Range>)> {
    let (line, offset) = target?;
    let mut fields = body.split_whitespace();
    let id = fields.next()?.to_owned();
    let mut spans = Vec::new();
    for field in fields {
        let (start, end) = field.split_once("..")?;
        let start = start.parse::<usize>().ok()?;
        let end = end.parse::<usize>().ok()?;
        line.get(start..end)?;
        spans.push((offset + start, offset + end));
    }
    (!spans.is_empty()).then_some((id, spans))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lintpile_core::{Location, Severity, Span};

    #[test]
    fn exact_keeps_multiplicity_and_checks_unicode_boundaries() {
        let path = Utf8Path::new("fixture.py");
        let line = Some(("é; f()", 40));
        assert!(parse("demo 1..2", line).is_none());
        assert!(parse("demo 4..8", line).is_none());
        let mut expected = Exact::default();
        expected.add(1, "demo 4..7", line).unwrap();
        let diag = Diagnostic::new(
            "demo",
            "test",
            Severity::Warning,
            "test",
            Location::file(path).with_span(Span::new(44, 47), None),
        );
        expected.record(path, &diag);
        expected.record(path, &diag);
        let mut report = RuleTestReport::default();
        expected.verify(path, &mut report);
        assert_eq!(report.failures.len(), 1);
    }
}
