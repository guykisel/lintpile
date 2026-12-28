//! Compare filesystem objects, not path strings. This is a preflight for
//! accidental aliases, not protection against concurrent path replacement.
use std::fs;
use std::io::ErrorKind;

use anyhow::{ensure, Context, Result};
use camino::Utf8Path;
use same_file::Handle;

enum Identity<'a> {
    Existing(Handle),
    Fresh { parent: Handle, name: &'a str },
}

impl<'a> Identity<'a> {
    fn inspect(path: &'a Utf8Path) -> Result<Self> {
        match fs::symlink_metadata(path) {
            Ok(_) => {
                // Follow live links, but never infer a fresh name from a dangling
                // link. Avoid opening special files such as FIFOs for reading.
                ensure!(fs::metadata(path)?.is_file(), "expected a regular file");
                Ok(Self::Existing(Handle::from_path(path)?))
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let parent = path
                    .parent()
                    .filter(|p| !p.as_str().is_empty())
                    .unwrap_or(Utf8Path::new("."));
                let name = path.file_name().context("expected a file name")?;
                Ok(Self::Fresh {
                    parent: Handle::from_path(parent)?,
                    name,
                })
            }
            Err(e) => Err(e.into()),
        }
    }

    fn aliases(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Existing(a), Self::Existing(b)) => a == b,
            (Self::Fresh { parent: a, name: x }, Self::Fresh { parent: b, name: y }) => {
                a == b && may_alias(x, y)
            }
            (Self::Existing(_), Self::Fresh { .. }) | (Self::Fresh { .. }, Self::Existing(_)) => {
                false
            }
        }
    }
}

fn may_alias(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        // Creating one file can make a previously absent DOS short name
        // resolve to it. Don't guess the volume's short-name generation policy.
        let ambiguous = |s: &str| {
            s.contains(':')
                || s.as_bytes()
                    .windows(2)
                    .any(|pair| pair[0] == b'~' && pair[1].is_ascii_digit())
        };
        let key = |s: &str| s.trim_end_matches([' ', '.']).to_uppercase();
        ambiguous(a) || ambiguous(b) || key(a) == key(b)
    } else if cfg!(target_os = "macos") {
        a.to_uppercase() == b.to_uppercase()
    } else {
        a == b
    }
}

pub(super) fn require_distinct(output: &Utf8Path, baseline: &Utf8Path) -> Result<()> {
    let context = || format!("cannot compare --output `{output}` with baseline `{baseline}`");
    let report = Identity::inspect(output).with_context(context)?;
    let snapshot = Identity::inspect(baseline).with_context(context)?;
    ensure!(
        !report.aliases(&snapshot),
        "--output `{output}` may conflict with baseline `{baseline}`; choose a separate report file"
    );
    Ok(())
}
