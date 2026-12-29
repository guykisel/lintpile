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
    use lintpile_formats::{probe, Signature};
    let message = match probe(Some(&file.prefix), None).ok()?.signature() {
        Signature::LfNormalizedPng => {
            "Staged PNG has an invalid, LF-normalized signature under Git text conversion"
        }
        Signature::PngWithIhdr if file.export_crlf => {
            "Git text conversion with eol=crlf damages this PNG signature on export"
        }
        Signature::PngWithIhdr => {
            "Git text conversion risks removing the PNG signature's carriage return on staging"
        }
        Signature::Png
        | Signature::Jpeg
        | Signature::JpegSegment
        | Signature::Html
        | Signature::Wave { .. }
        | Signature::LfsVersion => return None,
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
