//! Physical reference storage for the current Git revision. Ask Git which
//! directories are active; linked worktrees do not keep HEAD beside packed-refs.
use anyhow::{bail, ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};

use crate::git_path;
use crate::submission::{git_output, staged_git};

pub(super) fn paths(root: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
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
    storage(root, &output)
}

fn storage(root: &Utf8Path, output: &str) -> Result<Vec<Utf8PathBuf>> {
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
    match format {
        // Older Git echoes unknown rev-parse options and uses the files backend.
        "files\n" | "--show-ref-format\n" => {
            paths.push(common.join("packed-refs"));
            loose_refs(root, &mut paths)?;
        }
        "reftable\n" => {
            // The HEAD file is a placeholder. Both stacks can participate;
            // protect the manifest and tables without parsing their contents.
            for dir in [local, common]
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
            {
                for entry in dir.join("reftable").read_dir_utf8()? {
                    let entry = entry?;
                    if !entry.file_type()?.is_dir() {
                        paths.push(entry.into_path());
                    }
                }
            }
        }
        _ => bail!("unknown Git reference format"),
    }
    Ok(paths)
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
        let target = symbolic_target(&raw)?;
        let path = git_path(&git_output(
            root,
            &["rev-parse", "--path-format=absolute", "--git-path", target],
        )?)?;
        ensure!(!paths.contains(&path), "cyclic Git reference");
        paths.push(path);
        target.clone_into(&mut name);
    }
}

fn symbolic_target(raw: &str) -> Result<&str> {
    let target = raw
        .strip_suffix('\n')
        .context("missing symbolic Git reference")?;
    ensure!(
        target.starts_with("refs/") && !target.contains('\n'),
        "unexpected symbolic Git reference"
    );
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbolic_targets_are_single_ref_names() -> Result<()> {
        assert_eq!(
            symbolic_target("refs/heads/art/été\n")?,
            "refs/heads/art/été"
        );
        for invalid in [
            "refs/heads/main",
            "--help\n",
            "refs/heads/a\nrefs/heads/b\n",
        ] {
            assert!(symbolic_target(invalid).is_err());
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
            std::fs::write(tables.join("tables.list"), "one.ref\n")?;
            std::fs::write(tables.join("one.ref"), "fixture")?;
        }
        let dirs = format!("{local}\n{root}\n");
        let files = storage(root, &format!("{dirs}reftable\n"))?;
        for dir in [root, &local] {
            assert!(files.contains(&dir.join("reftable/one.ref")));
            assert!(files.contains(&dir.join("reftable/tables.list")));
            assert!(!files.contains(&dir.join("reftable/unrelated")));
        }
        assert!(storage(root, &format!("{dirs}unknown\n")).is_err());
        assert!(storage(root, &format!("extra\n{dirs}reftable\n")).is_err());
        Ok(())
    }
}
