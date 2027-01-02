use super::{Declaration, Encoding, EncodingCheck, Report};
use crate::RULE_UTF8_ENCODING;
use lintpile_core::{Diagnostic, Hint, RuleCategory, Severity};

pub(super) const RULE: Declaration = Declaration {
    id: RULE_UTF8_ENCODING,
    name: "Require valid UTF-8 text encoding",
    description: "Detects non-UTF-8 text. Recognized Unreal UTF-16LE localization files are exempt unless this rule is explicitly configured.",
    severity: Severity::Error,
    category: RuleCategory::Hygiene,
    fixable: false,
    tags: &["files", "encoding"],
    check: EncodingCheck {
        enabled: |cfg| cfg.check_utf8,
        evaluate: check_non_utf8,
    },
};

// rule-source: files/utf8-encoding bytes
fn check_non_utf8(input: Encoding, report: Report) -> Option<Diagnostic> {
    if input.decoded {
        return None;
    }
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(input.bytes, true);
    let guessed = detector.guess(None, true);
    Some(
        report
            .file(format!(
                "text file is not valid UTF-8 (detected encoding: `{}`)",
                guessed.name()
            ))
            .with_hint(
                Hint::new(format!(
                    "Convert this file from `{}` to UTF-8 (without BOM).",
                    guessed.name()
                ))
                .with_steps([
                    "Verify characters decode cleanly in your editor.",
                    "Re-save with UTF-8 encoding and no BOM.",
                ]),
            ),
    )
}
