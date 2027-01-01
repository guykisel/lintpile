use super::{Declaration, Evaluate, Report, TextCheck};
use crate::RULE_FINAL_NEWLINE;
use lintpile_core::{
    Diagnostic, FileContext, Fix, FixSafety, LineEndingStyle, RuleCategory, Severity, Span,
    TextEdit,
};

pub(super) const RULE: Declaration = Declaration {
    id: RULE_FINAL_NEWLINE,
    name: "Require final newline",
    description: "Ensures non-empty text files end with a trailing newline.",
    severity: Severity::Warning,
    category: RuleCategory::Hygiene,
    fixable: true,
    tags: &["files", "formatting"],
    check: TextCheck {
        enabled: |cfg| cfg.require_final_newline,
        evaluate: Evaluate::Newlines(check),
    },
};

// rule-source: files/final-newline scan
fn check(ctx: &FileContext, style: LineEndingStyle, report: &Report, diags: &mut Vec<Diagnostic>) {
    let Some(text) = ctx.text() else { return };
    if text.is_empty() || text.ends_with('\n') {
        return;
    }
    let end = text.len();
    let span = Span::new(end, end);
    let replacement = match style {
        LineEndingStyle::Lf => "\n",
        LineEndingStyle::Crlf => "\r\n",
    };

    diags.push(
        report
            .at(span, "file does not end with a trailing newline")
            .with_fix(Fix {
                message: "Append trailing newline".to_string(),
                safety: FixSafety::Unsafe,
                edits: vec![TextEdit {
                    span,
                    replacement: replacement.to_string(),
                }],
            }),
    );
}
