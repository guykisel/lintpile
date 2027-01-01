use super::{Declaration, Evaluate, Report, TextCheck};
use crate::RULE_NO_TRAILING_WHITESPACE;
use lintpile_core::{Diagnostic, FileContext, Fix, FixSafety, RuleCategory, Severity, TextEdit};

pub(super) const RULE: Declaration = Declaration {
    id: RULE_NO_TRAILING_WHITESPACE,
    name: "Forbid trailing whitespace",
    description: "Flags trailing spaces or tabs at the end of lines.",
    severity: Severity::Warning,
    category: RuleCategory::Hygiene,
    fixable: true,
    tags: &["files", "formatting"],
    check: TextCheck {
        enabled: |cfg| cfg.forbid_trailing_whitespace,
        evaluate: Evaluate::Text(check),
    },
};

// rule-source: files/no-trailing-whitespace scan
fn check(ctx: &FileContext, report: &Report, diags: &mut Vec<Diagnostic>) {
    // Markdown uses two trailing spaces for explicit line breaks; skip `.md` files.
    if ctx
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
    {
        return;
    }
    let Some(file) = ctx.source() else { return };
    for source in file.lines() {
        let content = source.text();
        let trimmed = content.trim_end_matches([' ', '\t']);
        if trimmed.len() < content.len()
            && let Some(suffix) = source.get(trimmed.len()..content.len())
        {
            let span = suffix.span();

            diags.push(
                report
                    .at(span, "trailing whitespace at end of line")
                    .with_context_fingerprint(content)
                    .with_fix(Fix {
                        message: "Remove trailing whitespace (review literal contents)".to_string(),
                        safety: FixSafety::Unsafe,
                        edits: vec![TextEdit {
                            span,
                            replacement: String::new(),
                        }],
                    }),
            );
        }
    }
}
