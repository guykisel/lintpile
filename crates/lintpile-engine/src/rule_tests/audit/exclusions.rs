//! Compare fixture-visible primary spans, not just totals or the first changed line.
use super::super::{
    evidence::{record_span, sort_spans, Cases, Hits},
    FixtureExpectations,
};
use super::{AuditReport, BTreeMap, FileContext, Finding, Linter, RuleAudit, Severity};
use lintpile_core::rule::ExclusionProbe;
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Protection {
    predicate: String,
    assertions: Vec<Assertion>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum Assertion {
    Ok { fixture: String, line: usize },
    Ruleid { fixture: String, line: usize },
    LintpileExact { fixture: String },
}

pub(super) fn inspect(
    cases: &Cases,
    linters: &[Box<dyn Linter>],
    definitions: &BTreeMap<String, RuleAudit>,
    report: &mut AuditReport,
) {
    for (id, info) in definitions {
        if info.eligible.is_empty() {
            continue;
        }
        for probe in linters.iter().flat_map(|l| l.exclusion_probes(id)) {
            match probe {
                ExclusionProbe::Budget(limit) => report.warn(
                    id, "exclusion-budget",
                    &format!("Stopped after {limit} deletions. Review remaining exclusions separately."),
                ),
                ExclusionProbe::Invalid(path) => report.warn(
                    id, "exclusion-invalid",
                    &format!("Removing {path} failed to compile. Review the predicate and dependent captures."),
                ),
                ExclusionProbe::Variant { predicate, linter } => {
                    report.findings.push(compare(cases, info, &predicate, linter.as_ref()));
                }
            }
        }
    }
}

fn compare(cases: &Cases, info: &RuleAudit, predicate: &str, variant: &dyn Linter) -> Finding {
    let id = info.id.as_str();
    let mut protected = None;
    let mut assertions = Vec::new();
    let mut example = None;
    let empty = Hits::new();
    for (ctx, cfg) in &cases.inputs {
        let path = &ctx.rel_path;
        if !info.eligible.contains(path) {
            continue;
        }
        let case = &cases.evidence[path];
        let before = case.observed.spans.get(id).unwrap_or(&empty);
        let mut after = Hits::new();
        for hit in variant
            .check_file(ctx, cfg)
            .iter()
            .filter(|d| d.rule_id == id)
        {
            record_span(&mut after, hit);
        }
        sort_spans(&mut after);
        let mut exact = case.verified_exact.contains(id);
        for line in before
            .keys()
            .chain(after.keys().filter(|line| !before.contains_key(line)))
        {
            let old = before.get(line).map_or(&[][..], Vec::as_slice);
            let new = after.get(line).map_or(&[][..], Vec::as_slice);
            if old == new {
                continue;
            }
            let start = assertions.len();
            case.expected
                .collect_controls(ctx, id, *line, (old, new), &mut exact, &mut assertions);
            if protected.is_some() {
                continue;
            }
            let message = if old.len() == new.len() {
                format!("Removing {predicate} changes match spans.")
            } else {
                format!(
                    "Removing {predicate} changes matches ({} to {}).",
                    old.len(),
                    new.len()
                )
            };
            if let Some(control) = assertions.get(start) {
                protected = Some(
                    Finding::new(
                        Severity::Hint,
                        "exclusion-protected",
                        Some(id),
                        &format!("{message} Protected by {}.", control.name()),
                    )
                    .at(path, Some(*line)),
                );
                continue;
            }
            example.get_or_insert_with(|| {
                Finding::new(
                    Severity::Warning,
                    "exclusion-unasserted",
                    Some(id),
                    &format!("{message} Add a distinguishing assertion or check exact spans."),
                )
                .at(path, Some(*line))
            });
        }
    }
    if let Some(mut finding) = protected {
        finding.protection = Some(Protection {
            predicate: predicate.to_owned(),
            assertions,
        });
        return finding;
    }
    example.unwrap_or_else(|| {
        Finding::new(
            Severity::Warning,
            "exclusion-witness",
            Some(id),
            &format!(
                "Removing {predicate} leaves matches unchanged. Try a distinguishing fixture."
            ),
        )
    })
}

impl Assertion {
    fn name(&self) -> &'static str {
        match self {
            Self::Ok { .. } => "ok",
            Self::Ruleid { .. } => "ruleid",
            Self::LintpileExact { .. } => "lintpile-exact",
        }
    }
}

type ByteRange = (usize, usize);

impl FixtureExpectations {
    fn collect_controls(
        &self,
        ctx: &FileContext,
        id: &str,
        line: usize,
        (old, new): (&[ByteRange], &[ByteRange]),
        exact: &mut bool,
        assertions: &mut Vec<Assertion>,
    ) {
        let fixture = || ctx.rel_path.as_str().replace('\\', "/");
        // Exact spans are one assertion per fixture and ID, even if many lines change.
        if *exact {
            assertions.push(Assertion::LintpileExact { fixture: fixture() });
            *exact = false;
        }
        if old.is_empty() && self.ok.get(&line).is_some_and(|ids| ids.contains_key(id)) {
            assertions.push(Assertion::Ok {
                fixture: fixture(),
                line,
            });
        } else if new.is_empty()
            && self
                .ruleid
                .get(&line)
                .is_some_and(|ids| ids.contains_key(id))
        {
            assertions.push(Assertion::Ruleid {
                fixture: fixture(),
                line,
            });
        }
    }
}
