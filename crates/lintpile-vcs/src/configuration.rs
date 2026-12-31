//! Git configuration supporting scoped selection, not configuration values.
use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};

use crate::submission::staged_git;

pub(super) fn paths(root: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
    let mut paths = BTreeSet::new();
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
