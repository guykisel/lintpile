//! Validate scope and expose the actual selection to host preflight.
use super::RunOptions;
use anyhow::{ensure, Result};
use camino::Utf8Path;
use lintpile_vcs::{ChangeScope, Snapshot};

/// Borrowed selection before analysis or edits. Hosts need not rediscover files
/// or infer input paths from diagnostics. Working paths are absolute for an
/// absolute root and include cache hits, but not later graph expansion.
pub enum SelectedInputs<'a> {
    Working(&'a mut dyn Iterator<Item = &'a Utf8Path>),
    Staged(&'a Snapshot),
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
