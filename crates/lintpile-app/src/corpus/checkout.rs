//! A cache entry must own a standalone checkout. Never allow discovery in its parent.
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use anyhow::{ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};

fn git() -> Command {
    let mut cmd = Command::new("git");
    // Hooks export repository-local paths, including the index and object store.
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if name.starts_with("GIT_")
            && !matches!(
                name.as_str(),
                "GIT_ALLOW_PROTOCOL"
                    | "GIT_PROTOCOL_FROM_USER"
                    | "GIT_CONFIG_GLOBAL"
                    | "GIT_CONFIG_NOSYSTEM"
                    | "GIT_ATTR_NOSYSTEM"
            )
        {
            cmd.env_remove(key);
        }
    }
    cmd.env("GIT_TERMINAL_PROMPT", "0").args([
        "--no-optional-locks",
        "-c",
        "core.hooksPath=/dev/null",
    ]);
    cmd
}

fn check_link(path: &Path) -> Result<()> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT also covers directory junctions.
        ensure!(
            meta.file_attributes() & 0x400 == 0,
            "redirected cache path: {}",
            path.display()
        );
    }
    ensure!(!meta.is_symlink(), "linked cache path: {}", path.display());
    Ok(())
}

struct Checkout<'a>(&'a Utf8Path);

impl Checkout<'_> {
    fn run(&self, args: &[&str]) -> Result<String> {
        let output = git()
            .current_dir(self.0)
            .arg("--git-dir=.git")
            .args(args)
            .output()?;
        ensure!(
            output.status.success(),
            "git {} failed in `{}` ({})",
            args[0],
            self.0,
            output.status
        );
        Ok(String::from_utf8(output.stdout)?)
    }

    fn validate(&self, url: &str) -> Result<()> {
        let meta = self.0.join(".git");
        check_link(meta.as_std_path())?;
        ensure!(
            meta.is_dir(),
            "expected a standalone checkout in `{}`",
            self.0
        );
        for entry in fs::read_dir(&meta)? {
            check_link(&entry?.path())?;
        }
        ensure!(
            !meta.join("commondir").try_exists()? && meta.join("index").is_file(),
            "shared or incomplete checkout in `{}`",
            self.0
        );
        let root = self.run(&["rev-parse", "--show-toplevel"])?;
        let expected = self.0.canonicalize()?;
        ensure!(
            !std::env::current_dir()?
                .canonicalize()?
                .starts_with(&expected),
            "refusing to update the caller's checkout"
        );
        ensure!(
            Path::new(root.trim_end_matches(['\n', '\r'])).canonicalize()? == expected,
            "unexpected worktree for `{}`",
            self.0
        );
        self.run(&["rev-parse", "--verify", "HEAD^{commit}"])?;
        let origin = self.run(&["remote", "get-url", "--all", "origin"])?;
        let actual = origin.trim_end_matches(['\n', '\r']);
        ensure!(
            actual == url || (Path::new(url).is_absolute() && Path::new(actual) == Path::new(url)),
            "unexpected origin in `{}`",
            self.0
        );
        ensure!(
            self.run(&[
                "status",
                "--porcelain",
                "--ignored",
                "--untracked-files=normal"
            ])?
            .is_empty(),
            "modified Git corpus checkout in `{}`; preserve local changes and use a clean cache",
            self.0
        );
        Ok(())
    }
}

pub(super) fn prepare(
    cache: &Utf8Path,
    name: &str,
    url: &str,
    rev: Option<&str>,
) -> Result<Utf8PathBuf> {
    ensure!(
        Utf8Path::new(name).file_name() == Some(name) && !name.eq_ignore_ascii_case(".git"),
        "expected a single checkout directory name"
    );
    ensure!(
        !url.is_empty() && !url.contains(['\r', '\n']),
        "expected one Git origin"
    );
    ensure!(
        rev.is_none_or(|r| !r.is_empty() && !r.contains(':')),
        "expected a single Git revision"
    );
    let dest = cache.join(name);
    for path in dest.as_std_path().ancestors() {
        check_link(path)?;
    }
    fs::create_dir_all(cache)?;
    // Git records an absolute origin when cloning a relative local directory.
    let local;
    let url = if Utf8Path::new(url).is_relative() && Utf8Path::new(url).is_dir() {
        local = camino::absolute_utf8(url)?;
        local.as_str()
    } else {
        url
    };
    if !dest.try_exists()? {
        let status = git()
            .args([
                "clone",
                "--template=",
                "--no-local",
                "--depth",
                "1",
                "--",
                url,
                dest.as_str(),
            ])
            .status()
            .context("cannot clone Git corpus target")?;
        ensure!(status.success(), "git clone failed for `{dest}`");
    }
    let checkout = Checkout(&dest);
    checkout.validate(url)?;
    if let Some(rev) = rev {
        // Give the sample a private pin. Never truncate a caller's FETCH_HEAD or
        // fall back to a possibly stale branch if fetching the requested pin fails.
        check_link(dest.join(".git/refs/lintpile").as_std_path())?;
        check_link(dest.join(".git/refs/lintpile/corpus").as_std_path())?;
        checkout.run(&[
            "fetch",
            "--no-write-fetch-head",
            "--no-tags",
            "--refmap=",
            "--depth",
            "1",
            "--no-recurse-submodules",
            "--",
            "origin",
            &format!("+{rev}:refs/lintpile/corpus"),
        ])?;
        checkout.run(&[
            "checkout",
            "--quiet",
            "--detach",
            "--no-recurse-submodules",
            "--no-overwrite-ignore",
            "refs/lintpile/corpus",
            "--",
        ])?;
    }
    Ok(dest)
}

#[test]
fn invalid_metadata_path_is_not_an_absent_cache_entry() {
    assert!(check_link(Path::new("invalid\0sample")).is_err());
}
