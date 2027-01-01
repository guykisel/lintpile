use super::{Declaration, Evaluate, Report, TextCheck};
use crate::RULE_NO_BIDI_TROJAN_SOURCE;
use lintpile_core::{Diagnostic, FileContext, Hint, RuleCategory, Severity, Span};

pub(super) const RULE: Declaration = Declaration {
    id: RULE_NO_BIDI_TROJAN_SOURCE,
    name: "Forbid Trojan Source BiDi & invisible Unicode Tag characters",
    description: "Detects Unicode bidirectional spoofing controls (CVE-2021-42574) and invisible Unicode Tag prompt-injection characters (U+E0000..U+E007F).",
    severity: Severity::Error,
    category: RuleCategory::Security,
    fixable: false,
    tags: &["files", "security", "unicode", "ai-safety"],
    check: TextCheck { enabled: |cfg| cfg.forbid_bidi_trojan_source, evaluate: Evaluate::Text(check) },
};

fn is_dangerous_bidi_or_tag(ch: char) -> Option<&'static str> {
    match ch {
        '\u{202A}'..='\u{202E}'
        | '\u{2066}'..='\u{2069}'
        | '\u{061C}'
        | '\u{200E}'
        | '\u{200F}' => {
            Some("Unicode bidirectional control character (Trojan Source CVE-2021-42574)")
        }
        '\u{E0000}'..='\u{E007F}' => {
            Some("invisible Unicode Tag character (hidden prompt-injection vector)")
        }
        _ => None,
    }
}

// rule-source: files/no-bidi-trojan-source scan
fn check(ctx: &FileContext, report: &Report, diags: &mut Vec<Diagnostic>) {
    let Some(text) = ctx.text() else { return };
    for (idx, ch) in text.char_indices() {
        if let Some(kind) = is_dangerous_bidi_or_tag(ch) {
            let span = Span::new(idx, idx + ch.len_utf8());

            diags.push(
                report.at(span, format!("detected {kind} (`U+{:04X}`)", ch as u32))
                .with_hint(
                    Hint::new("Remove hidden Unicode directional/tag control characters or encode intentional characters using explicit escape sequences.")
                        .with_steps([
                            "Inspect the surrounding tokens carefully for visual spoofing or hidden instructions.",
                            "Replace with ASCII or an explicit Unicode escape (`\\u{...}`) if genuinely needed in a localized string.",
                        ]),
                ),
            );
        }
    }
}
