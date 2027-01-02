use super::{Declaration, Report};
use crate::RULE_MAX_FILE_SIZE;
use lintpile_core::{Diagnostic, FileMetadata, FilesLinterConfig, Hint, RuleCategory, Severity};

pub(super) const RULE: Declaration = Declaration {
    id: RULE_MAX_FILE_SIZE,
    name: "Maximum file size limit",
    description: "Flags oversized files that should be tracked in Git LFS, Perforce typemap, or external asset storage.",
    severity: Severity::Warning,
    category: RuleCategory::Hygiene,
    fixable: false,
    tags: &["files", "vcs", "performance"],
    check: check_size,
};

// rule-source: files/max-file-size limit
fn check_size(file: &FileMetadata, cfg: &FilesLinterConfig, report: Report) -> Option<Diagnostic> {
    let limit = cfg.max_file_size_bytes?;
    if file.size <= limit {
        return None;
    }
    let message = format!(
        "file size ({} bytes) exceeds configured limit ({limit} bytes)",
        file.size
    );
    let hint = Hint::new(
        "Store large binary/media files in Git LFS, Perforce binary typemap, or external artifact storage.",
    )
    .with_steps([
        "Verify whether this large file belongs in source control.",
        "If required, track it with Git LFS or increase `linters.files.max_file_size_bytes` in `lintpile.toml`.",
    ]);
    Some(report.file(message).with_hint(hint))
}
