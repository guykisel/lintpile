use super::{Declaration, Evaluate, Report, TextCheck};
use crate::RULE_NO_MERGE_CONFLICTS;
use lintpile_core::{Diagnostic, FileContext, Hint, RuleCategory, Severity};

pub(super) const RULE: Declaration = Declaration {
    id: RULE_NO_MERGE_CONFLICTS,
    name: "Forbid leftover VCS merge conflict markers",
    description: "Detects unresolved `<<<<<<<`, `=======`, and `>>>>>>>` merge conflict markers in text, config, or scene files.",
    severity: Severity::Error,
    category: RuleCategory::Correctness,
    fixable: false,
    tags: &["files", "vcs", "correctness"],
    check: TextCheck { enabled: |cfg| cfg.forbid_merge_conflicts, evaluate: Evaluate::Text(check) },
};

// rule-source: files/no-merge-conflicts scan
fn check(ctx: &FileContext, report: &Report, diags: &mut Vec<Diagnostic>) {
    let Some(file) = ctx.source() else { return };
    let mut in_conflict = false;
    for source in file.lines() {
        let line = source.text();
        let start = line.starts_with("<<<<<<< ") || line == "<<<<<<<";
        let end = line.starts_with(">>>>>>> ") || line == ">>>>>>>";
        // A lone separator is common in Markdown and reStructuredText.
        if start || (end && !in_conflict) {
            let message = if start {
                "unresolved VCS merge conflict start marker (`<<<<<<<`)"
            } else {
                "unmatched VCS merge conflict end marker (`>>>>>>>`)"
            };
            let location = source.span();
            diags.push(
                report.at(location, message)
                .with_hint(Hint::new(
                    "Resolve the merge conflict completely and remove all `<<<<<<<`, `=======`, and `>>>>>>>` markers.",
                )),
            );
        }
        if start {
            in_conflict = true;
        } else if end {
            in_conflict = false;
        }
    }
}
