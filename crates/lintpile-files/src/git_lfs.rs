use super::{rule_meta, LINTER_NAME};
use lintpile_core::{
    rule::{GitFilterBlob, GitFilterFile, GitFilterRule},
    Diagnostic, Hint, LintpileConfig, Location, RuleCategory, RuleMaturity, RuleMetadata, Severity,
};

const RULE: &str = "files/git-lfs-pointer";

pub(super) fn metadata() -> RuleMetadata {
    RuleMetadata {
        maturity: RuleMaturity::Experimental,
        docs_url: Some("https://github.com/guykisel/lintpile/blob/main/docs/vcs-inputs.md#git-lfs-pointer-agreement".into()),
        ..rule_meta(
            RULE,
            "Git LFS pointer agreement",
            "Opt in to compare staged basic v1 pointers with versioned filter=lfs attributes.",
            Severity::Info,
            RuleCategory::Correctness,
            false,
            &["files", "vcs", "assets"],
        )
    }
}

pub(super) fn rule(config: &LintpileConfig) -> Option<GitFilterRule> {
    (config.linters.files.enabled && config.rules.get(RULE)?.to_severity().is_some()).then_some(
        GitFilterRule {
            driver: "lfs",
            check,
        },
    )
}

// rule-source: files/git-lfs-pointer bytes
fn check(file: &GitFilterFile) -> Option<Diagnostic> {
    let pointer = match &file.blob {
        GitFilterBlob::AtLeastOneKiB => false,
        GitFilterBlob::Complete(bytes) if bytes.is_empty() => return None,
        GitFilterBlob::Complete(bytes) => {
            lintpile_formats::basic_lfs_pointer(Some(bytes), Some(bytes.len() as u64)).is_ok()
        }
    };
    let (message, hint) = match (file.matches_driver, pointer) {
        (true, false) => (
            "Versioned filter=lfs but the staged blob is not a basic Git LFS v1 pointer",
            "Check for an extended pointer or an exclusion before re-staging from a known good copy.",
        ),
        (false, true) => (
            "Staged Git LFS pointer without versioned filter=lfs",
            "Check .gitattributes and how consumers obtain the payload. This may be an intentional fixture or another delivery system.",
        ),
        _ => return None,
    };
    Some(
        Diagnostic::new(
            RULE,
            LINTER_NAME,
            Severity::Info,
            message,
            Location::file(&file.path),
        )
        .with_category(RuleCategory::Correctness)
        .with_confidence(super::DEFAULT_CONFIDENCE)
        .with_hint(Hint::new(hint)),
    )
}
