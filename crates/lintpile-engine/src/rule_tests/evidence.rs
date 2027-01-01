//! Evidence belongs to one execution of the original fixture with its effective targets.
//! No diagnostic payloads, no sharing with masked inputs, fixes or mutated rules.
use super::{
    BTreeMap, BTreeSet, FileContext, FixtureExpectations, LintpileConfig, RuleTestReport,
    Utf8PathBuf,
};
use lintpile_core::{Diagnostic, FixSafety};
use serde::Serialize;

pub(super) type Hits = BTreeMap<usize, Vec<(usize, usize)>>;
pub(super) type Lines = BTreeMap<usize, BTreeMap<String, Hit>>;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Hit {
    Match,
    SafeEdit,
}

#[derive(Default, Serialize)]
pub(super) struct Observed {
    pub lines: Lines,
    pub spans: BTreeMap<String, Hits>,
}

impl Observed {
    pub fn record(&mut self, ctx: &FileContext, diag: Diagnostic, capture: &Capture<'_>) {
        if capture.needs_spans() && diag.location.span.is_some() {
            record_span(self.spans.entry(diag.rule_id.clone()).or_default(), &diag);
        }
        let line = diag.location.line_col.map_or(1, |lc| lc.line);
        let safe = !matches!(capture, Capture::Summary)
            && diag.fix.is_some_and(|mut fix| {
                fix.safety == FixSafety::Safe
                    && crate::autofix::group_changes_bytes(ctx, &mut fix.edits) == Ok(true)
            });
        let hit = self
            .lines
            .entry(line)
            .or_default()
            .entry(diag.rule_id)
            .or_insert(Hit::Match);
        if safe {
            *hit = Hit::SafeEdit;
        }
    }
}

pub(super) fn record_span(hits: &mut Hits, diag: &Diagnostic) {
    if let Some(span) = diag.location.span {
        let line = diag.location.line_col.map_or(1, |lc| lc.line);
        hits.entry(line).or_default().push((span.start, span.end));
    }
}

pub(super) fn sort_spans(hits: &mut Hits) {
    for spans in hits.values_mut() {
        spans.sort_unstable();
    }
}

#[derive(Serialize)]
pub(super) struct Evidence {
    pub expected: FixtureExpectations,
    pub verified_exact: BTreeSet<String>,
    pub observed: Observed,
}

#[derive(Serialize)]
pub(super) struct Fixture {
    fixture: String,
    #[serde(flatten)]
    evidence: Evidence,
}

#[derive(Serialize)]
pub struct DetailedReport {
    schema: &'static str,
    #[serde(flatten)]
    pub summary: RuleTestReport,
    fixtures: Vec<Fixture>,
}

/// Retain structured observations for the JSON consumer, not in ordinary test runs.
pub fn run_inline_rule_dirs_detailed(
    dirs: &[Utf8PathBuf],
    linters: &[Box<dyn super::Linter>],
    config: &LintpileConfig,
) -> anyhow::Result<DetailedReport> {
    details(
        dirs,
        linters,
        config,
        &lintpile_core::rule::rule_registrations(linters)?,
    )
}

pub fn registered_details(
    dirs: &[Utf8PathBuf],
    packs: &lintpile_core::rule::RegisteredPacks,
    config: &LintpileConfig,
) -> anyhow::Result<DetailedReport> {
    details(dirs, packs.linters(), config, packs.catalog())
}

fn details(
    dirs: &[Utf8PathBuf],
    linters: &[Box<dyn super::Linter>],
    config: &LintpileConfig,
    registry: &super::Registry,
) -> anyhow::Result<DetailedReport> {
    let mut fixtures = Vec::new();
    let summary = super::run_suite(
        dirs,
        linters,
        config,
        registry,
        &mut Capture::Detailed(&mut fixtures),
    )?;
    Ok(DetailedReport {
        schema: "lintpile.rule-tests.v1",
        summary,
        fixtures,
    })
}

#[derive(Default)]
pub(super) struct Cases {
    pub inputs: Vec<(FileContext, LintpileConfig)>,
    pub evidence: BTreeMap<Utf8PathBuf, Evidence>,
}

pub(super) enum Capture<'a> {
    Summary,
    Detailed(&'a mut Vec<Fixture>),
    Audit {
        cases: &'a mut Cases,
        exclusions: bool,
    },
}

impl Capture<'_> {
    fn needs_spans(&self) -> bool {
        matches!(
            self,
            Self::Detailed(_)
                | Self::Audit {
                    exclusions: true,
                    ..
                }
        )
    }

    // A failed fixture prevents every exclusion probe, but coverage still runs.
    pub fn discard_exclusions(&mut self) {
        if let Self::Audit { cases, exclusions } = self
            && *exclusions
        {
            *exclusions = false;
            for case in cases.evidence.values_mut() {
                case.observed.spans.clear();
            }
        }
    }

    pub fn finish(
        &mut self,
        ctx: FileContext,
        config: LintpileConfig,
        mut evidence: Evidence,
    ) -> anyhow::Result<()> {
        for hits in evidence.observed.spans.values_mut() {
            sort_spans(hits);
        }
        match self {
            Self::Summary => {}
            Self::Detailed(fixtures) => fixtures.push(Fixture {
                fixture: ctx.rel_path.as_str().replace('\\', "/"),
                evidence,
            }),
            Self::Audit { cases, exclusions } => {
                if !*exclusions {
                    evidence.observed.spans.clear();
                }
                // Only annotated lines can earn coverage. Spans for exclusion variants
                // must also include unannotated hits.
                evidence.observed.lines.retain(|line, _| {
                    evidence.expected.ruleid.contains_key(line)
                        || evidence.expected.ok.contains_key(line)
                });
                anyhow::ensure!(
                    cases
                        .evidence
                        .insert(ctx.rel_path.clone(), evidence)
                        .is_none(),
                    "duplicate fixture path across rule directories: {}",
                    ctx.rel_path
                );
                cases.inputs.push((ctx, config));
            }
        }
        Ok(())
    }
}

#[test]
fn audit_reuses_only_the_original_execution() {
    use super::{audit_rule_dirs, audit_with_exclusions};
    use lintpile_core::{Linter, RuleMetadata};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct Count(Arc<AtomicUsize>);
    impl Linter for Count {
        fn name(&self) -> &'static str {
            "counter"
        }
        fn rules(&self) -> Vec<RuleMetadata> {
            vec![]
        }
        fn check_file(&self, ctx: &FileContext, _: &LintpileConfig) -> Vec<Diagnostic> {
            if ctx.text().unwrap().contains("ruleid:") {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
            vec![]
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = camino::Utf8Path::from_path(tmp.path()).unwrap();
    let yaml = lintpile_smells::SmellsLinter::from_yaml_str(
        "id: test/demo\nlanguage: Python\nseverity: error\nmessage: test\nrule:\n  pattern: trace($X)\n  not:\n    pattern: trace(0)\n"
    ).unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let linters: Vec<Box<dyn Linter>> = vec![Box::new(yaml), Box::new(Count(Arc::clone(&calls)))];
    let config = LintpileConfig::default();
    for name in ["one.py", "two.py"] {
        std::fs::write(
            root.join(name),
            "# ruleid: test/demo\ntrace(1)\n# ok: test/demo\ntrace(0)\n",
        )
        .unwrap();
    }
    let ordinary = audit_rule_dirs(&[root], &linters, &config).unwrap();
    assert_eq!(ordinary.rules["test/demo"].positive, 2);
    assert_eq!(calls.swap(0, Ordering::Relaxed), 2);
    let probed = audit_with_exclusions(&[root], &linters, &config).unwrap();
    assert!(probed
        .findings
        .iter()
        .any(|f| f.code == "rule-audit/exclusion-protected"));
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}
