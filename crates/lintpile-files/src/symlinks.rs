use super::{rule_meta, LINTER_NAME, RULE_VALID_SYMLINKS};
use lintpile_core::{
    Confidence, Diagnostic, Hint, Location, RuleCategory, RuleMetadata, Severity, WorkspaceContext,
};

const LOST: &str = "files/lost-symlink";

pub(super) fn metadata() -> RuleMetadata {
    rule_meta(
        LOST,
        "Symlink replaced by its target path",
        "Flags a staged regular file containing exactly the previous Git symlink target path.",
        Severity::Warning,
        RuleCategory::Correctness,
        false,
        &["files", "vcs", "portability"],
    )
}

pub(super) fn replacement(path: &camino::Utf8Path) -> Diagnostic {
    Diagnostic::new(
        LOST, LINTER_NAME, Severity::Warning,
        "This staged file was a symlink and now contains just the former target path",
        Location::file(path),
    )
    .with_category(RuleCategory::Correctness)
    .with_confidence(Confidence::High)
    .with_hint(Hint::new("Check the staged file type. If unintended, restore the link or stage the actual file contents instead."))
}

// rule-source: files/valid-symlinks metadata
pub(super) fn check_workspace_symlinks(ctx: &WorkspaceContext, diags: &mut Vec<Diagnostic>) {
    for f in ctx.files.iter().filter(|f| f.metadata.is_symlink) {
        let Some(target) = &f.metadata.symlink_target else {
            continue;
        };
        if target.is_absolute() {
            diags.push(
                Diagnostic::new(
                    RULE_VALID_SYMLINKS,
                    LINTER_NAME,
                    Severity::Error,
                    format!("symlink points to absolute path `{target}`"),
                    Location::file(f.rel_path.clone()),
                )
                .with_category(RuleCategory::Correctness)
                .with_hint(Hint::new(
                    "Replace absolute symlinks with repository-relative symlinks or remove the symlink for Windows compatibility.",
                )),
            );
            continue;
        }
        if let Some(resolved) = f.rel_path.parent().map(|p| p.join(target)) {
            if !ctx.fs.exists(&resolved) {
                diags.push(
                    Diagnostic::new(
                        RULE_VALID_SYMLINKS,
                        LINTER_NAME,
                        Severity::Error,
                        format!("broken symlink target `{target}` (resolved `{resolved}` does not exist)"),
                        Location::file(f.rel_path.clone()),
                    )
                    .with_category(RuleCategory::Correctness)
                    .with_hint(Hint::new(
                        "Fix the symlink target or delete the dangling symlink.",
                    )),
                );
            }
        }
    }
}
