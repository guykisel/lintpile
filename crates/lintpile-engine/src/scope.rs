//! Validate scope and expose the actual selection to host preflight.
use super::{workspace, RunOptions};
use anyhow::{ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use ignore::WalkBuilder;
use lintpile_core::{
    fs::{working_targets, WorkingTarget},
    PathFilter,
};
use lintpile_vcs::{ChangeScope, Snapshot, VcsProvider};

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

// Match the first-line worktree pointers used by ignore 0.4.35 for
// info/exclude. A directory walk must not require a Git executable.
pub(super) fn linked_common_dir(marker: &Utf8Path) -> Option<Utf8PathBuf> {
    fn first_line(path: &Utf8Path) -> Option<String> {
        use std::io::{BufRead, BufReader, Read};
        // Bound pointer reads even for a malformed marker. Never resolve a
        // truncated line as a directory name.
        const LIMIT: u64 = 131_072;
        let file = std::fs::File::open(path).ok()?;
        let mut line = String::new();
        BufReader::new(file).take(LIMIT).read_line(&mut line).ok()?;
        if u64::try_from(line.len()).ok()? == LIMIT {
            return None;
        }
        line.lines().next().map(str::to_owned)
    }
    let line = first_line(marker)?;
    let local = marker.parent()?.join(line.strip_prefix("gitdir: ")?);
    let pointer = local.join("commondir");
    if !pointer.is_file() {
        return None;
    }
    let common = first_line(&pointer)?;
    Some(local.join(common))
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

pub(super) struct Discovery {
    pub files: Vec<(Utf8PathBuf, Utf8PathBuf)>,
    pub deleted: Vec<Utf8PathBuf>,
}

pub(super) fn discover_changes(
    root: &Utf8Path,
    vcs: &dyn VcsProvider,
    scope: &ChangeScope,
    filter: &PathFilter,
    apply_fixes: bool,
) -> Result<Discovery> {
    let changes = vcs.change_paths(scope)?;
    let select = |path: Utf8PathBuf| {
        let abs = vcs.root().join(path);
        let rel = abs.strip_prefix(root).ok()?;
        let rel = filter.matches(rel).then(|| rel.to_owned())?;
        Some((abs, rel))
    };
    // Filter before refusal: a conflict outside this workspace or its
    // include/exclude policy must not block unrelated edits.
    let mut files = Vec::new();
    let require_file = |abs: &Utf8Path, rel: &Utf8PathBuf, kind: &str| -> Result<()> {
        let targets = working_targets(root, std::slice::from_ref(rel))
            .with_context(|| format!("cannot inspect {kind} path {rel}"))?;
        ensure!(
            matches!(targets.first(), Some(WorkingTarget::Entry(_)))
                && std::fs::symlink_metadata(abs).is_ok_and(|m| m.is_file()),
            "{kind} path {rel} is not a regular working file"
        );
        Ok(())
    };
    for (abs, rel) in changes.unmerged.into_iter().filter_map(select) {
        ensure!(
            !apply_fixes,
            "unmerged path {rel}; resolve and stage before fix --changed"
        );
        require_file(&abs, &rel, "unmerged")?;
        files.push((abs, rel));
    }
    if !apply_fixes {
        for (abs, rel) in changes.type_changed.into_iter().filter_map(select) {
            require_file(&abs, &rel, "type-changed")?;
            files.push((abs, rel));
        }
    }
    let has_read_only = !files.is_empty();
    let required = vcs.requires_local_files(scope);
    for (abs, rel) in changes.files.into_iter().filter_map(select) {
        if required {
            require_file(&abs, &rel, "required")?;
        } else if !abs.is_file() {
            continue;
        }
        files.push((abs, rel));
    }
    if has_read_only {
        files.sort_unstable();
        files.dedup();
    }
    Ok(Discovery {
        files,
        deleted: changes
            .deleted
            .into_iter()
            .filter_map(select)
            .map(|(_, rel)| rel)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_pointer_reads_one_complete_line() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = Utf8Path::from_path(dir.path()).context("UTF-8 fixture")?;
        let marker = root.join(".git");
        let local = root.join("worktrees/artist");
        std::fs::create_dir_all(&local)?;
        std::fs::write(&marker, format!("gitdir: {local}\r\nunused\n"))?;
        assert_eq!(linked_common_dir(&marker), None);
        let pointer = local.join("commondir");
        std::fs::write(&pointer, "../..\r\nunused")?;
        assert_eq!(linked_common_dir(&marker), Some(local.join("../..")));
        std::fs::write(&pointer, "a".repeat(131_073))?;
        assert_eq!(linked_common_dir(&marker), None);
        Ok(())
    }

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
