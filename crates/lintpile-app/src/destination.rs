//! Compare filesystem objects, not path strings. This is a preflight for
//! accidental aliases, not protection against concurrent path replacement.
use std::fs;
use std::io::{self, BufWriter, ErrorKind, Write};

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

/// Only writers. An accepted baseline and loaded policy files are read-only
/// inputs, so they need not be distinct from each other.
pub(super) struct Artifacts<'a> {
    pub report: Option<&'a Utf8Path>,
    pub baseline: Option<&'a Utf8Path>,
    pub telemetry: Option<&'a Utf8Path>,
}

impl Artifacts<'_> {
    pub fn require_distinct(self, project: &lintpile_runner::Prepared) -> Result<()> {
        let roles = [
            ("--output", self.report),
            ("--write-baseline", self.baseline),
            ("telemetry.jsonl_path", self.telemetry),
        ];
        for (i, (role, path)) in roles.iter().enumerate() {
            let Some(path) = path else { continue };
            let compare = |other: &str, candidate: &Utf8Path| -> Result<()> {
                let context =
                    || format!("cannot compare {role} `{path}` with {other} `{candidate}`");
                let a = Identity::inspect(path).with_context(context)?;
                let b = Identity::inspect(candidate).with_context(context)?;
                ensure!(!a.aliases(&b), "{role} `{path}` may conflict with {other} `{candidate}`; choose separate files");
                Ok(())
            };
            for (other, candidate) in &roles[i + 1..] {
                if let Some(candidate) = candidate {
                    compare(other, candidate)?;
                }
            }
            if let Some(active) = &project.baseline_path {
                compare("baseline", active)?;
            }
            for source in &project.cfg.config_files {
                // Staged identifiers are relative to the provider, not the
                // project. Disk sources are already absolute.
                let input = project.vcs.root().join(source);
                if let Some(parent) = input.parent()
                    && !parent.try_exists()?
                {
                    // A staged parent directory can be absent on disk. None
                    // of these writers creates missing directories.
                    continue;
                }
                compare("config", &input)?;
            }
        }
        Ok(())
    }
}

pub(super) fn open_report(path: Option<&Utf8Path>) -> Result<BufWriter<Box<dyn Write>>> {
    let destination: Box<dyn Write> = if let Some(path) = path {
        Box::new(
            fs::File::create(path)
                .with_context(|| format!("failed to create output file `{path}`"))?,
        )
    } else {
        Box::new(io::stdout().lock())
    };
    Ok(BufWriter::new(destination))
}
