//! Validate scope and expose the actual selection to host preflight.
use super::{workspace, RunOptions};
use anyhow::{ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use ignore::WalkBuilder;
use lintpile_vcs::{ChangeScope, Snapshot};

/// Borrowed after workspace analysis, before cache publication or edits.
/// Working paths are absolute for an absolute root. They include cache hits
/// and graph companions, plus existing ignore policies in walked directories
/// and their parents. These inputs need not have diagnostics or eligible fixes.
pub enum SelectedInputs<'a> {
    Working(&'a mut dyn Iterator<Item = &'a Utf8Path>),
    Staged(&'a Snapshot),
}

pub(super) fn walk_directory(
    target: &Utf8Path,
    evidence: &mut workspace::WorkspaceEvidence,
    select: &mut impl FnMut(Utf8PathBuf),
) -> Result<()> {
    // WalkBuilder also loads ignore rules from canonical walk-root parents.
    if let Ok(base) = target.canonicalize_utf8() {
        for parent in base.ancestors().skip(1) {
            evidence.walked(parent);
        }
    }
    let mut walker = WalkBuilder::new(target.as_std_path());
    walker
        .hidden(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true);
    for entry in walker.build() {
        let entry = entry?;
        if entry.file_type().is_some_and(|kind| kind.is_dir()) {
            evidence.walked(
                Utf8Path::from_path(entry.path()).context("non-UTF-8 workspace directory")?,
            );
            continue;
        }
        let is_file_or_symlink = entry
            .file_type()
            .is_some_and(|ft| ft.is_file() || ft.is_symlink());
        if !is_file_or_symlink {
            continue;
        }
        let abs = Utf8PathBuf::try_from(entry.into_path()).context("non-UTF-8 workspace path")?;
        select(abs);
    }
    Ok(())
}

impl RunOptions {
    pub(super) fn validate_scope(&self) -> Result<()> {
        let staged = matches!(self.change_scope, Some(ChangeScope::Staged));
        if matches!(self.change_scope, Some(ChangeScope::PendingChangelist(_))) {
            ensure!(!self.apply_fixes, "pending changelist checks are read-only");
        }
        if self.change_scope.is_some() {
            ensure!(
                self.paths.is_empty(),
                "use either explicit paths or a VCS scope"
            );
        }
        ensure!(
            !staged || !self.apply_fixes,
            "staged files are read-only, use check --staged"
        );
        ensure!(
            staged || self.submission.is_none(),
            "submissions require staged scope"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_scope_refuses_writes() {
        let mut options = RunOptions {
            change_scope: Some(ChangeScope::PendingChangelist("default".into())),
            ..RunOptions::default()
        };
        options.validate_scope().unwrap();
        options.apply_fixes = true;
        assert!(options
            .validate_scope()
            .unwrap_err()
            .to_string()
            .contains("read-only"));
    }
}
