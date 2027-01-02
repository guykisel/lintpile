use super::{Declaration, Encoding, EncodingCheck, Report};
use crate::RULE_NO_BOM;
use lintpile_core::{Diagnostic, Fix, FixSafety, Hint, RuleCategory, Severity, Span, TextEdit};

pub(super) const RULE: Declaration = Declaration {
    id: RULE_NO_BOM,
    name: "Forbid Byte Order Mark (BOM)",
    description: "Detects UTF-8 and UTF-16 BOM headers. Recognized Unreal UTF-16LE localization files are exempt unless this rule is explicitly configured.",
    severity: Severity::Warning,
    category: RuleCategory::Hygiene,
    fixable: true,
    tags: &["files", "encoding", "cross-platform"],
    check: EncodingCheck {
        enabled: |cfg| cfg.forbid_bom,
        evaluate: check_bom,
    },
};

// Any path may be consumed as exact bytes. Removing a BOM is not a safe edit.
// rule-source: files/no-bom bytes
fn check_bom(input: Encoding, report: Report) -> Option<Diagnostic> {
    if input.bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let span = Span::new(0, 3);
        return Some(
            report
                .at(span, "file starts with a UTF-8 Byte Order Mark (BOM)")
                .with_fix(Fix {
                    message: "Remove UTF-8 BOM".to_string(),
                    safety: FixSafety::Unsafe,
                    edits: vec![TextEdit {
                        span,
                        replacement: String::new(),
                    }],
                }),
        );
    }
    if input.bytes.starts_with(&[0xFF, 0xFE]) || input.bytes.starts_with(&[0xFE, 0xFF]) {
        let mut hit = report.file("file starts with a UTF-16 Byte Order Mark (BOM)");
        hit.severity = Severity::Error;
        return Some(hit.with_hint(Hint::new(
            "Re-save this file as UTF-8 without BOM so cross-platform tools and compilers read it consistently.",
        )));
    }
    None
}
