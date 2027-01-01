use super::{Declaration, Evaluate, Report, TextCheck};
use crate::RULE_LINE_ENDINGS;
use lintpile_core::{
    Diagnostic, FileContext, Fix, FixSafety, LineEndingStyle, RuleCategory, Severity, Span,
    TextEdit,
};

pub(super) const RULE: Declaration = Declaration {
    id: RULE_LINE_ENDINGS,
    name: "Consistent line endings",
    description: "Enforces configured LF or CRLF line endings and flags mixed line endings.",
    severity: Severity::Warning,
    category: RuleCategory::Hygiene,
    fixable: true,
    tags: &["files", "formatting", "cross-platform"],
    check: TextCheck {
        enabled: |_| true,
        evaluate: Evaluate::Newlines(check),
    },
};

// Any path may be consumed as exact bytes. Newline edits are not safe.
// rule-source: files/line-endings scan
fn check(
    ctx: &FileContext,
    expected: LineEndingStyle,
    report: &Report,
    diags: &mut Vec<Diagnostic>,
) {
    let Some(text) = ctx.text() else { return };
    let edits = match expected {
        LineEndingStyle::Lf => collect_non_lf_edits(text.as_bytes()),
        LineEndingStyle::Crlf => collect_non_crlf_edits(text.as_bytes()),
    };
    let Some(first) = edits.first() else { return };
    let span = first.span;
    let expected_name = match expected {
        LineEndingStyle::Lf => "LF (`\\n`)",
        LineEndingStyle::Crlf => "CRLF (`\\r\\n`)",
    };

    diags.push(
        report
            .at(
                span,
                format!(
                    "found {} line ending(s) not matching expected {expected_name}",
                    edits.len()
                ),
            )
            .with_fix(Fix {
                message: format!("Normalize all line endings to {expected_name}"),
                safety: FixSafety::Unsafe,
                edits,
            }),
    );
}

fn collect_non_lf_edits(bytes: &[u8]) -> Vec<TextEdit> {
    let mut edits = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            let end = if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i + 2
            } else {
                i + 1
            };
            edits.push(TextEdit {
                span: Span::new(i, end),
                replacement: "\n".to_string(),
            });
            i = end;
        } else {
            i += 1;
        }
    }
    edits
}

fn collect_non_crlf_edits(bytes: &[u8]) -> Vec<TextEdit> {
    let mut edits = Vec::new();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' && (i == 0 || bytes[i - 1] != b'\r') {
            edits.push(TextEdit {
                span: Span::new(i, i + 1),
                replacement: "\r\n".to_string(),
            });
        }
    }
    edits
}
