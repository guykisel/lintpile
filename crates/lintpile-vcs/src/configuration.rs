//! Git configuration supporting scoped selection, not configuration values.
use std::collections::BTreeSet;
use std::env;
use std::path::PathBuf;

use anyhow::{ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};

use crate::submission::staged_git;

pub(super) fn paths(root: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
    let mut paths = config_roots(root)?;
    let mut includes = false;
    query(root, &["--list", "--name-only"], |origin, key| {
        if let Some(file) = origin {
            paths.insert(file);
        }
        includes |= is_include(key);
        Ok(())
    })?;
    // An active include containing only comments has no per-key origin.
    // Ask Git to expand paths. Relative paths start at the including file,
    // not the repository. Conservatively cover inactive targets too.
    if includes {
        query(
            root,
            &["--path", "--get-regexp", r"^include(if\..*)?\.path$"],
            |origin, record| {
                let separator = record
                    .iter()
                    .position(|b| *b == b'\n')
                    .context("expected Git include path")?;
                let name = std::str::from_utf8(&record[separator + 1..])?;
                let parent = origin.as_deref().and_then(Utf8Path::parent).unwrap_or(root);
                let target = parent.join(name);
                if target.is_file() {
                    paths.insert(target);
                }
                Ok(())
            },
        )?;
    }
    Ok(paths.into_iter().collect())
}

// Per-key origins cannot identify an empty or comment-only input. Local
// and worktree config are already reserved with the reference storage.
fn config_roots(root: &Utf8Path) -> Result<BTreeSet<Utf8PathBuf>> {
    let mut candidates = Vec::new();
    // Keep original global spellings: git var normalizes .. across links
    // and uses newline framing, unlike Git's actual global configuration read.
    if let Some(path) = env::var_os("GIT_CONFIG_GLOBAL") {
        candidates.push(PathBuf::from(path));
    } else {
        let home = env::var_os("HOME").map(PathBuf::from);
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME").filter(|dir| !dir.is_empty()) {
            candidates.push(PathBuf::from(xdg).join("git/config"));
        } else if let Some(dir) = &home {
            candidates.push(dir.join(".config/git/config"));
        }
        if let Some(dir) = home {
            candidates.push(dir.join(".gitconfig"));
        } else if cfg!(windows) {
            // Git for Windows can synthesize HOME independently of the
            // host. Only split its list on Windows, where LF is not a
            // filename character.
            if let Some(list) = git_var(root, "GIT_CONFIG_GLOBAL")? {
                candidates.extend(list.split('\n').map(PathBuf::from));
            }
        }
    }
    if env::var_os("GIT_CONFIG_NOSYSTEM").as_deref() != Some("1".as_ref())
        && let Some(path) = git_var(root, "GIT_CONFIG_SYSTEM")?
    {
        ensure!(
            !path.contains('\n'),
            "ambiguous Git system configuration path"
        );
        candidates.push(PathBuf::from(path));
    }
    candidates
        .into_iter()
        .map(|path| root.as_std_path().join(path))
        .filter(|path| path.is_file())
        .map(|path| Ok(Utf8PathBuf::try_from(path)?))
        .collect()
}

fn git_var(root: &Utf8Path, name: &str) -> Result<Option<String>> {
    let output = staged_git(root).args(["var", name]).output()?;
    // git var exits 1 for a known but unset variable, e.g. disabled system config.
    if output.status.code() == Some(1) && output.stdout.is_empty() {
        return Ok(None);
    }
    ensure!(
        output.status.success(),
        "cannot query {name} with git var (requires Git 2.42 or later)"
    );
    let text = std::str::from_utf8(&output.stdout)?;
    let value = text
        .strip_suffix('\n')
        .context("expected Git configuration paths")?;
    Ok(Some(value.to_owned()))
}

fn is_include(key: &[u8]) -> bool {
    key == b"include.path"
        || key
            .strip_prefix(b"includeif.")
            .is_some_and(|rest| rest.ends_with(b".path"))
}

// Git emits alternating NUL-terminated origins and records. Keys can
// contain arbitrary subsection bytes: neither decode nor log them.
fn query(
    root: &Utf8Path,
    args: &[&str],
    mut visit: impl FnMut(Option<Utf8PathBuf>, &[u8]) -> Result<()>,
) -> Result<()> {
    let output = staged_git(root)
        .env_remove("GIT_CONFIG")
        .args(["config", "--null", "--show-origin"])
        .args(args)
        .output()?;
    ensure!(
        output.status.success(),
        "cannot query Git configuration paths"
    );
    let mut fields = output.stdout.split_inclusive(|byte| *byte == 0);
    while let Some(origin) = fields.next() {
        let record = fields
            .next()
            .and_then(|field| field.strip_suffix(&[0]))
            .context("missing Git configuration record")?;
        let file = origin
            .strip_prefix(b"file:")
            .map(|name| {
                let name = name
                    .strip_suffix(&[0])
                    .context("expected Git origin terminator")?;
                Ok::<_, anyhow::Error>(root.join(std::str::from_utf8(name)?))
            })
            .transpose()?;
        visit(file, record)?;
    }
    Ok(())
}

#[test]
fn include_keys_are_not_arbitrary_path_settings() {
    assert!(is_include(b"include.path"));
    assert!(is_include(b"includeif.onbranch:main.path"));
    assert!(!is_include(b"includeif.path"));
    assert!(!is_include(b"filter.lfs.path"));
}
