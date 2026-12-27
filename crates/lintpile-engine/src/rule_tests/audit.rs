mod exclusions;

use super::{
    companion_path, parse_expectations, run_suite, BTreeMap, FileContext, Linter, LintpileConfig,
    Result, RuleTestReport, Utf8Path,
};
use lintpile_core::{FixSafety, RuleAudit, Severity};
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
}

impl AuditReport {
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
    let mut cases = Vec::new();
    let tests = run_suite(dirs, linters, config, Some(&mut cases))?;
    check_unique_paths(&cases)?;
    let mut report = AuditReport {
        schema: "lintpile.rule-audit.v1",
        fixtures: cases.len(),
        rules: BTreeMap::new(),
        findings: Vec::new(),
    };
    let mut registry = BTreeMap::new();
    let mut definitions = BTreeMap::new();
    for linter in linters {
        for meta in linter.rules() {
            let id = meta.id.clone();
            if registry.insert(id.clone(), meta).is_some() {
                report.findings.push(Finding::new(
                    Severity::Error,
                    "duplicate-id",
                    Some(&id),
                    "Resolve conflicting IDs across registered rules",
                ));
            }
        }
        for info in linter.audit_rules(&cases) {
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
        report.findings.push(
            Finding::new(Severity::Error, "fixture", None, message).at(&fail.fixture, fail.line),
        );
    }
    if cases.is_empty() {
        report.findings.push(Finding::new(
            Severity::Error,
            "empty",
            None,
            "Add annotated fixtures or select the correct directory",
        ));
    }
    for (ctx, cfg) in &cases {
        check_controls(
            ctx,
            cfg,
            linters,
            &registry,
            &definitions,
            &tests,
            &mut report,
        );
    }
    if probe_exclusions && !report.failed() {
        exclusions::inspect(&cases, linters, &definitions, &mut report);
    }
    for (id, info) in definitions {
        report_branch_losses(&mut report, &info);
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
        if registry.get(&id).is_some_and(|m| m.fixable) && !report.rules[&id].golden {
            report.warn(
                &id,
                "untested-fix",
                "Add a passing .fixed example where this rule's safe fix changes bytes. Review unsafe edits separately",
            );
        }
    }
    Ok(report)
}

fn check_unique_paths(cases: &[(FileContext, LintpileConfig)]) -> Result<()> {
    // Eligibility and golden results are keyed by the pack-relative path.
    let mut paths = std::collections::BTreeSet::new();
    for (ctx, _) in cases {
        anyhow::ensure!(
            paths.insert(&ctx.rel_path),
            "duplicate fixture path across rule directories: {}",
            ctx.rel_path
        );
    }
    Ok(())
}

fn report_branch_losses(report: &mut AuditReport, info: &RuleAudit) {
    let id = &info.id;
    let asserted = &report.rules[id].asserted;
    for (branch, losses) in &info.branch_losses {
        if losses.iter().any(|(path, lines)| {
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
    cfg: &LintpileConfig,
    linters: &[Box<dyn Linter>],
    registry: &BTreeMap<String, lintpile_core::RuleMetadata>,
    definitions: &BTreeMap<String, RuleAudit>,
    tests: &RuleTestReport,
    report: &mut AuditReport,
) {
    let text = ctx.text().unwrap_or_default();
    let expected = parse_expectations(text);
    let lines: Vec<_> = text.lines().collect();
    let path = &ctx.rel_path;
    let golden = companion_path(&ctx.abs_path, "fixed").is_some_and(|p| p.is_file())
        && !tests.failures.iter().any(|f| f.fixture == *path);
    let mut hits = BTreeMap::new();
    for diag in linters.iter().flat_map(|l| l.check_file(ctx, cfg)) {
        let line = diag.location.line_col.map_or(1, |lc| lc.line);
        let safe = diag.fix.is_some_and(|mut fix| {
            fix.safety == FixSafety::Safe
                && crate::autofix::group_changes_bytes(ctx, &mut fix.edits) == Ok(true)
        });
        *hits.entry((line, diag.rule_id)).or_insert(false) |= safe;
    }
    for (positive, controls) in [(true, expected.ruleid), (false, expected.ok)] {
        for (line, ids) in controls {
            for id in ids {
                if let Some(problem) = control_problem(
                    &id,
                    registry.contains_key(&id),
                    definitions.get(&id),
                    path,
                    lines.get(line - 1).copied(),
                ) {
                    report.findings.push(problem.at(path, Some(line - 1)));
                    continue;
                }
                if let Some(coverage) = report.rules.get_mut(&id) {
                    let hit = hits.get(&(line, id)).copied();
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
    example: Option<&str>,
) -> Option<Finding> {
    if !registered {
        return Some(Finding::new(
            Severity::Error,
            "unknown",
            Some(id),
            "Use an ID from the effective rule registry",
        ));
    }
    if example.is_none_or(|l| l.trim().is_empty()) {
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
    // None means no diagnostic. A matching diagnostic may lack a safe edit.
    fn record(&mut self, positive: bool, hit: Option<bool>, golden: bool) {
        match (positive, hit) {
            (true, Some(safe_edit)) => {
                self.positive += 1;
                self.golden |= golden && safe_edit;
            }
            (false, None) => self.negative += 1,
            _ => {}
        }
    }
}
