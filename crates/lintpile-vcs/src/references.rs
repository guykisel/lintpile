//! Physical reference storage for the current and comparison revisions. Ask Git which
//! directories are active; linked worktrees do not keep HEAD beside packed-refs.
use anyhow::{bail, ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};

use crate::git_path;
use crate::submission::{git_output, staged_git};

#[derive(Clone, Copy)]
pub(super) enum Scope {
    Current,
    Comparison,
}

pub(super) fn paths(root: &Utf8Path, scope: Scope) -> Result<Vec<Utf8PathBuf>> {
    let output = git_output(
        root,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--absolute-git-dir",
            "--git-common-dir",
            "--show-ref-format",
        ],
    )?;
    storage(root, &output, scope)
}

fn storage(root: &Utf8Path, output: &str, scope: Scope) -> Result<Vec<Utf8PathBuf>> {
    // Fixed arity: an embedded newline cannot silently invent another path.
    let [local, common, format] = output.split_inclusive('\n').collect::<Vec<_>>()[..] else {
        bail!("ambiguous Git reference directories");
    };
    let local = git_path(local)?;
    let common = git_path(common)?;
    let mut paths = vec![
        local.join("HEAD"),
        local.join("commondir"),
        local.join("gitdir"),
        common.join("config"),
        local.join("config.worktree"),
    ];
    let marker = root.join(".git");
    if marker.is_file() {
        paths.push(marker);
    }
    let directories = [&local, &common]
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>();
    if matches!(scope, Scope::Comparison) {
        // Even --include-root-refs can omit FETCH_HEAD and MERGE_HEAD.
        // Git can also resolve ordinary filenames here as revisions. Do not
        // parse the expression or walk into object stores and other subtrees.
        for dir in &directories {
            direct_files(dir, &mut paths)?;
        }
    }
    match format {
        // Older Git echoes unknown rev-parse options and uses the files backend.
        "files\n" | "--show-ref-format\n" => {
            paths.push(common.join("packed-refs"));
            loose_refs(root, &mut paths)?;
            if matches!(scope, Scope::Comparison) {
                comparison_refs(root, &local, &common, &mut paths)?;
            }
        }
        "reftable\n" => {
            // The HEAD file is a placeholder. Both stacks can participate;
            // protect the manifest and tables without parsing their contents.
            for dir in directories {
                direct_files(&dir.join("reftable"), &mut paths)?;
            }
        }
        _ => bail!("unknown Git reference format"),
    }
    Ok(paths)
}

fn direct_files(dir: &Utf8Path, paths: &mut Vec<Utf8PathBuf>) -> Result<()> {
    for entry in dir.read_dir_utf8()? {
        let path = entry?.into_path();
        // Follow a live file alias, but never open directories or special files.
        if path.metadata()?.is_file() {
            paths.push(path);
        }
    }
    Ok(())
}

// A revision expression need not have a symbolic full name, and resolving
// a symbolic ref can discard intermediate names. Protect the visible ref
// namespace in one query instead of trying to parse Git revision syntax.
fn comparison_refs(
    root: &Utf8Path,
    local: &Utf8Path,
    common: &Utf8Path,
    paths: &mut Vec<Utf8PathBuf>,
) -> Result<()> {
    // HEAD is not listed below. A linked checkout can also refer to
    // main-worktree/HEAD, whose log lives in the common directory.
    paths.push(local.join("logs/HEAD"));
    if local != common {
        paths.push(common.join("logs/HEAD"));
    }
    let names = git_output(root, &["for-each-ref", "--format=%(refname)"])?;
    for record in names.split_inclusive('\n') {
        let name = ref_name(record)?;
        // git-worktree(1), REFS: these three namespaces are worktree-private.
        let dir = if name.starts_with("refs/bisect/")
            || name.starts_with("refs/rewritten/")
            || name.starts_with("refs/worktree/")
        {
            local
        } else {
            common
        };
        paths.push(dir.join(name));
        // Packing a ref does not move its history into packed-refs.
        // Use the same worktree mapping for both, without reading logs.
        let history = dir.join("logs").join(name);
        if history.try_exists()? {
            paths.push(history);
        }
    }
    Ok(())
}

fn loose_refs(root: &Utf8Path, paths: &mut Vec<Utf8PathBuf>) -> Result<()> {
    // Include intermediate symbolic refs and the loose name even when
    // unborn or packed: creating it would shadow the current resolution.
    let mut name = String::from("HEAD");
    loop {
        let output = staged_git(root)
            .args(["symbolic-ref", "--quiet", "--no-recurse", &name])
            .output()
            .context("resolve symbolic Git reference")?;
        if output.status.code() == Some(1) {
            return Ok(());
        }
        ensure!(
            output.status.success(),
            "cannot resolve symbolic Git reference"
        );
        let raw = String::from_utf8(output.stdout)?;
        let target = ref_name(&raw)?;
        let path = git_path(&git_output(
            root,
            &["rev-parse", "--path-format=absolute", "--git-path", target],
        )?)?;
        ensure!(!paths.contains(&path), "cyclic Git reference");
        paths.push(path);
        target.clone_into(&mut name);
    }
}

fn ref_name(raw: &str) -> Result<&str> {
    let target = raw.strip_suffix('\n').context("missing Git reference")?;
    ensure!(
        target.starts_with("refs/") && !target.contains('\n'),
        "unexpected Git reference"
    );
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbolic_targets_are_single_ref_names() -> Result<()> {
        assert_eq!(ref_name("refs/heads/art/été\n")?, "refs/heads/art/été");
        for invalid in [
            "refs/heads/main",
            "--help\n",
            "refs/heads/a\nrefs/heads/b\n",
        ] {
            assert!(ref_name(invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn reftable_preserves_both_stacks_without_following_subdirectories() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = Utf8Path::from_path(tmp.path()).context("fixture path")?;
        let local = root.join("worktrees/other");
        for dir in [root, &local] {
            let tables = dir.join("reftable");
            std::fs::create_dir_all(tables.join("unrelated"))?;
            std::fs::write(dir.join("FETCH_HEAD"), "fixture")?;
            std::fs::write(tables.join("unrelated/nested"), "fixture")?;
            std::fs::write(tables.join("tables.list"), "one.ref\n")?;
            std::fs::write(tables.join("one.ref"), "fixture")?;
        }
        let dirs = format!("{local}\n{root}\n");
        let files = storage(root, &format!("{dirs}reftable\n"), Scope::Comparison)?;
        let current = storage(root, &format!("{dirs}reftable\n"), Scope::Current)?;
        for dir in [root, &local] {
            assert!(files.contains(&dir.join("FETCH_HEAD")));
            assert!(!current.contains(&dir.join("FETCH_HEAD")));
            assert!(!files.contains(&dir.join("reftable/unrelated/nested")));
            assert!(files.contains(&dir.join("reftable/one.ref")));
            assert!(files.contains(&dir.join("reftable/tables.list")));
            assert!(!files.contains(&dir.join("reftable/unrelated")));
        }
        assert!(storage(root, &format!("{dirs}unknown\n"), Scope::Current).is_err());
        assert!(storage(root, &format!("extra\n{dirs}reftable\n"), Scope::Current).is_err());
        Ok(())
    }
}
