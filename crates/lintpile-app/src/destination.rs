//! Compare filesystem objects, not path strings. This is a preflight for
//! accidental aliases, not protection against concurrent path replacement.
use std::fs;
use std::io::{self, BufWriter, ErrorKind, Write};

use anyhow::{ensure, Context, Result};
use camino::Utf8Path;
use same_file::Handle;

pub(super) fn require_regular_name(role: &str, path: &Utf8Path) -> Result<()> {
    // A new stream is not a new file. Leave drive prefixes alone.
    ensure!(
        !cfg!(windows)
            || !path.components().any(
                |part| matches!(part, camino::Utf8Component::Normal(name) if name.contains(':'))
            ),
        "{role} cannot use an alternate data stream as a new file: `{path}`"
    );
    Ok(())
}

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

/// One invocation's mutually exclusive file roles. A baseline can be an
/// accepted input or a requested output, never both (enforced by the runner).
pub(super) struct Artifacts<'a> {
    pub report: Option<&'a Utf8Path>,
    pub baseline: Option<&'a Utf8Path>,
    pub telemetry: Option<&'a Utf8Path>,
}

impl Artifacts<'_> {
    pub fn require_distinct(self) -> Result<()> {
        let roles = [
            ("--output", self.report),
            ("baseline", self.baseline),
            ("telemetry.jsonl_path", self.telemetry),
        ];
        for (i, (role, path)) in roles.iter().enumerate() {
            let Some(path) = path else { continue };
            for (other, candidate) in &roles[i + 1..] {
                let Some(candidate) = candidate else { continue };
                let context =
                    || format!("cannot compare {role} `{path}` with {other} `{candidate}`");
                let a = Identity::inspect(path).with_context(context)?;
                let b = Identity::inspect(candidate).with_context(context)?;
                ensure!(
                    !a.aliases(&b),
                    "{role} `{path}` may conflict with {other} `{candidate}`; choose separate files"
                );
            }
        }
        Ok(())
    }
}

pub(super) fn check_outputs(
    report: Option<&Utf8Path>,
    baseline: Option<&Utf8Path>,
    project: &lintpile_runner::Prepared,
    snapshot: Option<&lintpile_vcs::Snapshot>,
) -> Result<()> {
    let telemetry = project.cfg.telemetry.enabled_sink();
    Artifacts {
        report,
        baseline: baseline.or(project.baseline_path.as_deref()),
        telemetry,
    }
    .require_distinct()?;
    let Some(snapshot) = snapshot else {
        return Ok(());
    };
    // Resolve output handles once, then inspect one working counterpart at a time.
    // Only writers belong here: an active baseline is read-only.
    let mut outputs = Vec::new();
    for (role, path) in [
        ("--output", report),
        ("--write-baseline", baseline),
        ("telemetry.jsonl_path", telemetry),
    ] {
        let Some(path) = path else { continue };
        require_regular_name(role, path)?;
        let identity = Identity::inspect(path)
            .with_context(|| format!("cannot inspect staged check {role} `{path}`"))?;
        outputs.push((role, path, identity));
    }
    if outputs.is_empty() {
        return Ok(());
    }
    for relative in snapshot.staged_paths() {
        let working = project.root.join(relative);
        // None of these writers creates directories. A missing parent cannot
        // contain an existing alias or a creatable output.
        if let Some(parent) = working.parent()
            && !parent.try_exists()?
        {
            continue;
        }
        let input = Identity::inspect(&working)
            .with_context(|| format!("cannot inspect working path of staged input `{relative}`"))?;
        for (role, path, output) in &outputs {
            ensure!(!output.aliases(&input), "{role} `{path}` may overwrite the working copy of staged input `{relative}`; choose a separate file");
        }
    }
    Ok(())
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
