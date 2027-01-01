//! Keep old graph keys independent of file selection across Git diffs.
use super::{run_vcs_cmd, submission, ChangeScope, GitProvider};
use anyhow::{bail, Context, Result};
use camino::Utf8PathBuf;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
enum Destination {
    Regular,
    Other,
}

/// Paths relative to the provider root. A path may be both selected and deleted:
/// an index deletion can be followed by a working restore, or vice versa.
#[derive(Default)]
pub struct ChangePaths {
    /// Ordinary candidates for file analysis, subject to working discovery.
    pub files: Vec<Utf8PathBuf>,
    /// Read-only candidates with unresolved index stages, even if also
    /// reported modified. These are not ordinary edit targets.
    pub unmerged: BTreeSet<Utf8PathBuf>,
    /// Regular destinations of Git type changes. Check working bytes only;
    /// a type transition alone never grants edit permission.
    pub type_changed: BTreeSet<Utf8PathBuf>,
    /// Deletions in the comparison, not evidence of current disk absence.
    pub deleted: Vec<Utf8PathBuf>,
}

impl GitProvider {
    pub(super) fn select_changes(&self, scope: &ChangeScope) -> Result<ChangePaths> {
        let mut paths = ChangePaths::default();
        let mut types = BTreeMap::new();
        match scope {
            ChangeScope::PendingChangelist(_) => bail!("--changelist requires Perforce"),
            ChangeScope::WorkingTree => {
                // Later working transitions supersede the index destination.
                self.diff_paths(&["--cached"], &mut paths, &mut types)?;
                self.diff_paths(&[], &mut paths, &mut types)?;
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
                    &mut types,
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
        // Neither an accompanying M nor an untracked spelling can turn a
        // conflict or a type change into an ordinary edit candidate.
        paths
            .files
            .retain(|path| !paths.unmerged.contains(path) && !types.contains_key(path));
        for (path, destination) in types {
            if matches!(destination, Destination::Regular) && !paths.unmerged.contains(&path) {
                paths.type_changed.insert(path);
            }
        }
        paths.files.sort_unstable();
        paths.files.dedup();
        Ok(paths)
    }

    fn diff_paths(
        &self,
        range: &[&str],
        paths: &mut ChangePaths,
        types: &mut BTreeMap<Utf8PathBuf, Destination>,
    ) -> Result<()> {
        // Raw records carry both modes without a second index query. Disabling
        // rename detection keeps one path per header, even for exact moves.
        let mut args = vec!["diff", "--no-renames", "--raw", "-z", "--diff-filter=AMDUT"];
        args.extend_from_slice(range);
        let raw = run_vcs_cmd("git", &self.root, &args)?;
        let mut fields = raw.split_terminator('\0');
        while let Some(header) = fields.next() {
            // :old-mode new-mode old-oid new-oid status NUL path NUL
            let mut parts = header.split_ascii_whitespace();
            let mode = parts.nth(1).context("missing Git destination mode")?;
            let status = parts.nth(2).context("missing Git diff status")?;
            let path = fields
                .next()
                .filter(|s| !s.is_empty())
                .context("missing Git diff path")?;
            match status {
                "A" | "M" => paths.files.push(path.into()),
                "U" => {
                    paths.unmerged.insert(path.into());
                }
                "T" => {
                    let destination = match mode {
                        "100644" | "100755" => Destination::Regular,
                        "120000" | "160000" => Destination::Other,
                        _ => bail!("unexpected Git type change mode {mode:?}"),
                    };
                    types.insert(path.into(), destination);
                }
                "D" => {
                    types.remove(camino::Utf8Path::new(path));
                    paths.deleted.push(path.into());
                }
                _ => bail!("unexpected Git diff status {status:?}"),
            }
        }
        Ok(())
    }
}
