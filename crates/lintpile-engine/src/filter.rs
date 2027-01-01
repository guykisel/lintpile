use super::{
    BTreeMap, Diagnostic, Engine, FileAnalysisOutput, FileContext, Linter, LintpileConfig,
    SuppressionIndex, Utf8PathBuf,
};
use lintpile_core::observation::{Decision, Observation};

impl Engine {
    /// Observe one project-relative file without adding it to the selection.
    /// Only for uncached checks; evidence is local to each run.
    pub fn watch_rule(&mut self, path: Utf8PathBuf, id: String) {
        self.watch = Some((path, id));
    }
}

pub(super) fn filtered(
    ctx: &FileContext,
    proposed: usize,
    kept: &[Diagnostic],
    suppressed: &BTreeMap<String, usize>,
) -> Option<Box<Observation>> {
    let id = ctx.watched_rule()?;
    Some(Box::new(match ctx.rule_decision() {
        None => Observation::Unavailable,
        Some(Decision::Skipped(reason)) => Observation::Skipped(reason),
        Some(Decision::Evaluated {
            matcher_calls,
            matches,
        }) => Observation::Evaluated {
            matcher_calls,
            matches,
            proposed,
            suppressed: suppressed.get(id).copied().unwrap_or_default(),
            kept: count(id, kept),
        },
    }))
}

pub(super) fn count(id: &str, diagnostics: &[Diagnostic]) -> usize {
    diagnostics.iter().filter(|d| d.rule_id == id).count()
}

pub(super) fn collect(outputs: &[FileAnalysisOutput]) -> Observation {
    let mut observations = outputs.iter().filter_map(|out| out.observation.as_deref());
    match (observations.next(), observations.next()) {
        (None, _) => Observation::NotScanned,
        (Some(one), None) => *one,
        _ => Observation::Unavailable,
    }
}

pub(super) fn suppressions(
    ctx: &FileContext,
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
) -> Option<SuppressionIndex> {
    let text = ctx.text()?;
    if !text.contains("lintpile-ignore") {
        return None;
    }
    linters
        .iter()
        .find_map(|l| l.suppressions(ctx, config))
        .or_else(|| Some(SuppressionIndex::parse(text)))
}

pub(super) fn filter_diagnostics(
    raw_diags: Vec<Diagnostic>,
    config: &LintpileConfig,
    suppressions: Option<&SuppressionIndex>,
) -> (Vec<Diagnostic>, BTreeMap<String, usize>) {
    let mut kept = Vec::new();
    let mut suppressed_by_rule = BTreeMap::new();
    for mut diag in raw_diags {
        let Some(effective_sev) = config.effective_severity(&diag.rule_id, diag.severity) else {
            continue;
        };
        diag.severity = effective_sev;
        let line = diag.location.line_col.map(|lc| lc.line);
        if suppressions.is_some_and(|s| s.is_suppressed(&diag.rule_id, line)) {
            *suppressed_by_rule.entry(diag.rule_id).or_default() += 1;
            continue;
        }
        kept.push(diag);
    }
    (kept, suppressed_by_rule)
}
