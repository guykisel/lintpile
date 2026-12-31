//! Translate the common check and fix selection into a runner invocation.
use anyhow::{bail, Result};
use camino::{Utf8Path, Utf8PathBuf};
use clap::Args;
use lintpile_runner::{Invocation, Selection};
use lintpile_vcs::ChangeScope;

use super::{CliVcs, RuleOptions};

#[derive(Debug, Args)]
pub(super) struct SharedScopeArgs {
    /// Files or directories relative to the current directory, or absolute paths.
    /// With no paths or VCS scope, analyze the workspace root.
    paths: Vec<Utf8PathBuf>,

    /// Only check working-tree modified/untracked files via VCS.
    #[arg(long, conflicts_with_all = ["staged", "since"])]
    changed: bool,

    /// Only check staged / pending-submit files via VCS.
    #[arg(long, conflicts_with_all = ["changed", "since"])]
    staged: bool,

    /// Only check files changed since the given VCS ref / changelist.
    #[arg(long, value_name = "REF", conflicts_with_all = ["changed", "staged"])]
    since: Option<String>,

    /// Override VCS detection (`auto`, `git`, `perforce`, `lore`, `none`).
    #[arg(long)]
    vcs: Option<CliVcs>,
}

impl SharedScopeArgs {
    pub(super) fn invocation<'a>(
        self,
        cwd: &'a Utf8Path,
        options: &'a RuleOptions,
        changelist: Option<String>,
    ) -> Result<Invocation<'a>> {
        let selection = match self.change_scope(changelist) {
            Some(scope) => {
                if !self.paths.is_empty() {
                    bail!("use either explicit paths or a VCS scope");
                }
                Selection::Changes(scope)
            }
            None if self.paths.is_empty() => Selection::Workspace,
            None => Selection::Paths(self.paths),
        };
        Ok(Invocation {
            cwd,
            config: options.config.as_deref(),
            vcs: self.vcs.map(Into::into),
            selection,
        })
    }

    fn change_scope(&self, changelist: Option<String>) -> Option<ChangeScope> {
        if let Some(cl) = changelist {
            Some(ChangeScope::PendingChangelist(cl))
        } else if self.changed {
            Some(ChangeScope::WorkingTree)
        } else if self.staged {
            Some(ChangeScope::Staged)
        } else {
            self.since.clone().map(ChangeScope::SinceRef)
        }
    }
}
