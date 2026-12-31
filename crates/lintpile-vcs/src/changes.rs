//! Keep old graph keys independent of file selection across Git diffs.
use super::{run_vcs_cmd, submission, ChangeScope, GitProvider};
use anyhow::{bail, Context, Result};
use camino::Utf8PathBuf;

/// Paths relative to the provider root. A path may occur in both lists:
/// an index deletion can be followed by a working restore, or vice versa.
#[derive(Default)]
pub struct ChangePaths {
    /// Ordinary candidates for file analysis, subject to working discovery.
    pub files: Vec<Utf8PathBuf>,
    /// Read-only candidates with unresolved index stages, even if also
    /// reported modified. These are not ordinary edit targets.
    pub unmerged: std::collections::BTreeSet<Utf8PathBuf>,
    /// Deletions in the comparison, not evidence of current disk absence.
    pub deleted: Vec<Utf8PathBuf>,
}

impl GitProvider {
    pub(super) fn select_changes(&self, scope: &ChangeScope) -> Result<ChangePaths> {
        let mut paths = ChangePaths::default();
        match scope {
            ChangeScope::PendingChangelist(_) => bail!("--changelist requires Perforce"),
            ChangeScope::WorkingTree => {
                self.diff_paths(&[], &mut paths)?;
                self.diff_paths(&["--cached"], &mut paths)?;
                let others = run_vcs_cmd(
                    "git",
                    &self.root,
                    &["ls-files", "--others", "--exclude-standard", "-z"],
                )?;
                paths
                    .files
                    .extend(others.split_terminator('\0').map(Utf8PathBuf::from));
            }
            ChangeScope::SinceRef(base) => {
                self.diff_paths(
                    &["--end-of-options", &format!("{base}...HEAD"), "--"],
                    &mut paths,
                )?;
            }
            // Exact staged graphs use Submission. Preserve the legacy file-only query.
            ChangeScope::Staged => {
                let raw = submission::git_output(
                    &self.root,
                    &[
                        "diff",
                        "--cached",
                        "--ignore-submodules=none",
                        "--name-only",
                        "-z",
                        "--diff-filter=ACMR",
                    ],
                )?;
                paths
                    .files
                    .extend(raw.split_terminator('\0').map(Utf8PathBuf::from));
            }
        }
        // U and M may name the same path in a single working diff.
        if !paths.unmerged.is_empty() {
            paths.files.retain(|path| !paths.unmerged.contains(path));
        }
        paths.files.sort_unstable();
        paths.files.dedup();
        Ok(paths)
    }

    fn diff_paths(&self, range: &[&str], paths: &mut ChangePaths) -> Result<()> {
        // Always one status and one path per record, even for exact moves.
        let mut args = vec![
            "diff",
            "--no-renames",
            "--name-status",
            "-z",
            "--diff-filter=AMDU",
        ];
        args.extend_from_slice(range);
        let raw = run_vcs_cmd("git", &self.root, &args)?;
        let mut fields = raw.split_terminator('\0');
        while let Some(status) = fields.next() {
            let path = fields
                .next()
                .filter(|s| !s.is_empty())
                .context("missing Git diff path")?;
            match status {
                "A" | "M" => paths.files.push(path.into()),
                "U" => {
                    paths.unmerged.insert(path.into());
                }
                "D" => paths.deleted.push(path.into()),
                _ => bail!("unexpected Git diff status {status:?}"),
            }
        }
        Ok(())
    }
}
