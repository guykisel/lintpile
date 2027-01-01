mod exclusions;

use super::{
    companion_path,
    evidence::{Cases, Hit},
    run_suite, BTreeMap, Capture, Evidence, FileContext, Linter, LintpileConfig, Result,
    RuleTestReport, Utf8Path,
};
use lintpile_core::{RuleAudit, Severity};
use serde::Serialize;

#[derive(Serialize)]
pub struct AuditReport {
    pub schema: &'static str,
    pub fixtures: usize,
    pub rules: BTreeMap<String, Coverage>,
    pub findings: Vec<Finding>,
}

#[derive(Serialize, Default)]
pub struct Coverage {
    #[serde(skip)]
    asserted: BTreeMap<camino::Utf8PathBuf, std::collections::BTreeSet<usize>>,
    pub origins: Vec<String>,
    pub positive: usize,
    pub negative: usize,
    pub golden: bool,
}

#[derive(Serialize)]
pub struct Finding {
    pub code: String,
    pub severity: Severity,
    pub rule_id: Option<String>,
    pub fixture: Option<String>,
    pub line: Option<usize>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    protection: Option<exclusions::Protection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mismatch: Option<super::Mismatch>,
}

impl AuditReport {
    fn empty() -> Self {
        Self {
            schema: "lintpile.rule-audit.v1",
            fixtures: 0,
            rules: BTreeMap::new(),
            findings: Vec::new(),
        }
    }

    /// Never credit a fixture to one of several owners of the same ID.
    pub fn duplicate(error: &lintpile_core::rule::DuplicateRule) -> Self {
        Self {
            findings: vec![Finding::new(
                Severity::Error,
                "duplicate-id",
                Some(&error.id),
                &error.to_string(),
            )],
            ..Self::empty()
        }
    }

    pub fn failed(&self) -> bool {
        self.findings.iter().any(|f| f.severity == Severity::Error)
    }

    fn warn(&mut self, id: &str, code: &str, message: &str) {
        self.findings
            .push(Finding::new(Severity::Warning, code, Some(id), message));
    }
}

impl Finding {
    fn new(severity: Severity, code: &str, id: Option<&str>, message: &str) -> Self {
        Self {
            code: format!("rule-audit/{code}"),
            severity,
            rule_id: id.map(String::from),
            fixture: None,
            line: None,
            message: message.into(),
            protection: None,
            mismatch: None,
        }
    }
    fn at(mut self, path: &Utf8Path, line: Option<usize>) -> Self {
        self.fixture = Some(path.as_str().replace('\\', "/"));
        self.line = line;
        self
    }
}

pub fn audit_rules(
    dir: &Utf8Path,
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
) -> Result<AuditReport> {
    audit_rule_dirs(&[dir], linters, config)
}

/// Evaluate coverage once across all supplied fixture roots.
pub fn audit_rule_dirs(
    dirs: &[impl AsRef<Utf8Path>],
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
) -> Result<AuditReport> {
    audit(dirs, linters, config, false)
}

/// Run the normal audit and opt into bounded exclusion deletion probes.
pub fn audit_with_exclusions(
    dirs: &[impl AsRef<Utf8Path>],
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
) -> Result<AuditReport> {
    audit(dirs, linters, config, true)
}

fn audit(
    dirs: &[impl AsRef<Utf8Path>],
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
    probe_exclusions: bool,
) -> Result<AuditReport> {
    let registry = match lintpile_core::rule::rule_registrations(linters) {
        Ok(registry) => registry,
        Err(error) => return Ok(AuditReport::duplicate(&error)),
    };
    inspect(dirs, linters, config, probe_exclusions, &registry)
}

pub fn audit_registered(
    dirs: &[impl AsRef<Utf8Path>],
    packs: &lintpile_core::rule::RegisteredPacks,
    config: &LintpileConfig,
    probe_exclusions: bool,
) -> Result<AuditReport> {
    inspect(
        dirs,
        packs.linters(),
        config,
        probe_exclusions,
        packs.catalog(),
    )
}

fn inspect(
    dirs: &[impl AsRef<Utf8Path>],
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
    probe_exclusions: bool,
    registry: &super::Registry,
) -> Result<AuditReport> {
    let mut cases = Cases::default();
    let tests = run_suite(
        dirs,
        linters,
        config,
        registry,
        &mut Capture::Audit {
            cases: &mut cases,
            exclusions: probe_exclusions,
        },
    )?;
    let mut report = AuditReport {
        fixtures: cases.inputs.len(),
        ..AuditReport::empty()
    };
    let mut definitions = BTreeMap::new();
    for linter in linters {
        for info in linter.audit_rules(&cases.inputs) {
            report.rules.insert(
                info.id.clone(),
                Coverage {
                    origins: info.origins.clone(),
                    ..Coverage::default()
                },
            );
            definitions.insert(info.id.clone(), info);
        }
    }
    for fail in &tests.failures {
        let message = fail.message.lines().next().unwrap_or("Fixture failed");
        let mut finding =
            Finding::new(Severity::Error, "fixture", None, message).at(&fail.fixture, fail.line);
        finding.mismatch.clone_from(&fail.mismatch);
        report.findings.push(finding);
    }
    if cases.inputs.is_empty() {
        report.findings.push(Finding::new(
            Severity::Error,
            "empty",
            None,
            "Add annotated fixtures or select the correct directory",
        ));
    }
    for (ctx, _) in &cases.inputs {
        check_controls(
            ctx,
            &cases.evidence[&ctx.rel_path],
            registry,
            &definitions,
            &tests,
            &mut report,
        );
    }
    if probe_exclusions && !report.failed() {
        exclusions::inspect(&cases, linters, &definitions, &mut report);
    }
    for (id, info) in definitions {
        report_branch_losses(&mut report, &info, &cases);
        if info.changed_override {
            report.warn(
                &id,
                "override",
                "Confirm the final definition intentionally replaces the earlier one",
            );
        }
        for (code, message) in info.warnings {
            report.warn(&id, code, &message);
        }
        if report.rules[&id].positive == 0 {
            report.warn(
                &id,
                "missing-positive",
                "Add a ruleid example that produces this finding",
            );
        }
        if report.rules[&id].negative == 0 {
            report.warn(
                &id,
                "missing-negative",
                "Add an eligible ok example differing by one fact",
            );
        }
        if registry.get(&id).is_some_and(|m| m.metadata.fixable) && !report.rules[&id].golden {
            report.warn(
                &id,
                "untested-fix",
                "Add a passing .fixed example where this rule's safe fix changes bytes. Review unsafe edits separately",
            );
        }
    }
    Ok(report)
}

fn report_branch_losses(report: &mut AuditReport, info: &RuleAudit, cases: &Cases) {
    let id = &info.id;
    let asserted = &report.rules[id].asserted;
    for (branch, losses) in &info.branch_losses {
        if info.branch_span_changes.get(branch).is_some_and(|paths| {
            paths.iter().any(|path| {
                cases
                    .evidence
                    .get(path)
                    .is_some_and(|e| e.verified_exact.contains(id))
            })
        }) || losses.iter().any(|(path, lines)| {
            asserted
                .get(path)
                .is_some_and(|targets| lines.iter().any(|line| targets.contains(line)))
        }) {
            continue;
        }
        let finding = if let Some((path, line)) = losses
            .iter()
            .find_map(|(path, lines)| lines.first().map(|line| (path, *line)))
        {
            let message = format!("Removing any[{branch}] loses matches without breaking a positive assertion. Add a ruleid directive above this example.");
            Finding::new(Severity::Warning, "branch-unasserted", Some(id), &message)
                .at(path, Some(line))
        } else {
            let message = format!("Removing any[{branch}] changes diagnostics but keeps every matching line. Isolate the alternative or test the diagnostic details.");
            Finding::new(Severity::Warning, "branch-detail", Some(id), &message)
        };
        report.findings.push(finding);
    }
}

fn check_controls(
    ctx: &FileContext,
    evidence: &Evidence,
    registry: &super::Registry,
    definitions: &BTreeMap<String, RuleAudit>,
    tests: &RuleTestReport,
    report: &mut AuditReport,
) {
    let expected = &evidence.expected;
    let path = &ctx.rel_path;
    let golden = companion_path(&ctx.abs_path, "fixed").is_some_and(|p| p.is_file())
        && !tests.failures.iter().any(|f| f.fixture == *path);
    for (positive, controls) in [(true, &expected.ruleid), (false, &expected.ok)] {
        for (&line, ids) in controls {
            for (id, origin) in ids {
                // The suite already reported the unsupported directive. Even
                // a pack with audit metadata cannot earn file coverage for it.
                if registry.get(id).is_some_and(|rule| rule.workspace_only) {
                    continue;
                }
                if let Some(problem) = control_problem(
                    id,
                    registry.contains_key(id),
                    definitions.get(id),
                    path,
                    expected.dangling.contains(&line),
                ) {
                    report.findings.push(problem.at(path, Some(origin.line)));
                    continue;
                }
                if let Some(coverage) = report.rules.get_mut(id) {
                    let hit = evidence
                        .observed
                        .lines
                        .get(&line)
                        .and_then(|ids| ids.get(id))
                        .copied();
                    if positive && hit.is_some() {
                        coverage
                            .asserted
                            .entry(path.clone())
                            .or_default()
                            .insert(line);
                    }
                    coverage.record(positive, hit, golden);
                }
            }
        }
    }
}

fn control_problem(
    id: &str,
    registered: bool,
    info: Option<&RuleAudit>,
    path: &Utf8Path,
    dangling: bool,
) -> Option<Finding> {
    if !registered {
        return Some(Finding::new(
            Severity::Error,
            "unknown",
            Some(id),
            "Use an ID from the effective rule registry",
        ));
    }
    if dangling {
        return Some(Finding::new(
            Severity::Error,
            "dangling",
            Some(id),
            "Place the directive immediately above its example",
        ));
    }
    if info.is_some_and(|rule| !rule.eligible.contains(path)) {
        return Some(Finding::new(
            Severity::Warning,
            "inactive",
            Some(id),
            "Check severity, language, path filters and fixture targets",
        ));
    }
    None
}

impl Coverage {
    fn record(&mut self, positive: bool, hit: Option<Hit>, golden: bool) {
        match (positive, hit) {
            (true, Some(hit)) => {
                let safe_edit = hit == Hit::SafeEdit;
                self.positive += 1;
                self.golden |= golden && safe_edit;
            }
            (false, None) => self.negative += 1,
            _ => {}
        }
    }
}
