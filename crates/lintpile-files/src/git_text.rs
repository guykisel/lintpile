use super::{rule_meta, LINTER_NAME};
use lintpile_core::{
    rule::GitTextFile, Confidence, Diagnostic, Hint, LintpileConfig, Location, RuleCategory,
    RuleMetadata, Severity,
};

const RULE: &str = "files/git-text-png";

pub(super) fn metadata() -> RuleMetadata {
    rule_meta(
        RULE,
        "Git text conversion of PNG data",
        "Checks forced text conversion against PNG signatures in the proposed Git submission.",
        Severity::Warning,
        RuleCategory::Correctness,
        false,
        &["files", "vcs", "assets"],
    )
}

pub(super) fn rule(config: &LintpileConfig) -> Option<lintpile_core::rule::GitTextRule> {
    (config.linters.files.enabled && config.effective_severity(RULE, Severity::Warning).is_some())
        .then_some(lintpile_core::rule::GitTextRule {
            extensions: &["png", "apng"],
            check,
        })
}

// rule-source: files/git-text-png bytes
fn check(file: &GitTextFile) -> Option<Diagnostic> {
    // Require the first chunk's length and type too. A normalized signature is
    // evidence of damage, not proof of which tool removed the carriage return.
    let bytes = &file.prefix;
    let message = if bytes.starts_with(b"\x89PNG\n\x1a\n\0\0\0\rIHDR") {
        "Staged PNG has an invalid, LF-normalized signature under Git text conversion"
    } else if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR") {
        return None;
    } else if file.export_crlf {
        "Git text conversion with eol=crlf damages this PNG signature on export"
    } else {
        "Git text conversion risks removing the PNG signature's carriage return on staging"
    };
    let hint = Hint::new(
        "Set -text in the applicable .gitattributes and re-stage from a known good binary copy.",
    );
    Some(
        Diagnostic::new(
            RULE,
            LINTER_NAME,
            Severity::Warning,
            message,
            Location::file(&file.path),
        )
        .with_category(RuleCategory::Correctness)
        .with_confidence(Confidence::High)
        .with_hint(hint),
    )
}
