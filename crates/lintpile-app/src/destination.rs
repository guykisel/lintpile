//! Compare filesystem objects, not path strings. This is a preflight for
//! accidental aliases, not protection against concurrent path replacement.
use std::fs;
use std::io::{self, BufWriter, ErrorKind, Write};
use std::path::Path;

use anyhow::{ensure, Context, Result};
use camino::Utf8Path;
use lintpile_engine::SelectedInputs;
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
    fn inspect(path: &'a Path) -> Result<Self> {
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
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                let name = path
                    .file_name()
                    .and_then(std::ffi::OsStr::to_str)
                    .context("expected a UTF-8 file name")?;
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
                    .array_windows()
                    .any(|pair| matches!(pair, [b'~', b'0'..=b'9']))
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
struct Artifacts<'a> {
    pub report: Option<&'a Utf8Path>,
    pub baseline: Option<&'a Utf8Path>,
    pub trace: Option<&'a Utf8Path>,
    pub telemetry: Option<&'a Utf8Path>,
}

impl Artifacts<'_> {
    pub fn require_distinct(self) -> Result<()> {
        let roles = [
            ("--output", self.report),
            ("baseline", self.baseline),
            ("telemetry.jsonl_path", self.telemetry),
            ("--trace-perf", self.trace),
        ];
        for (i, (role, path)) in roles.iter().enumerate() {
            let Some(path) = path else { continue };
            for (other, candidate) in &roles[i + 1..] {
                let Some(candidate) = candidate else { continue };
                distinct(role, path, other, candidate)?;
            }
        }
        Ok(())
    }
}

fn check_vcs_inputs(
    vcs: &dyn lintpile_vcs::VcsProvider,
    scope: &lintpile_vcs::ChangeScope,
    overwrites: bool,
    counterpart: impl Fn(&str, &Utf8Path, &Path) -> Result<()>,
) -> Result<()> {
    if overwrites {
        for path in vcs
            .configuration_paths()
            .context("cannot resolve VCS configuration")?
        {
            counterpart("VCS configuration", vcs.root(), path.as_std_path())?;
        }
    }
    for path in vcs.index_paths().context("cannot resolve VCS index")? {
        counterpart("VCS index", vcs.root(), path.as_std_path())?;
    }
    for path in vcs
        .reference_paths_for(scope)
        .context("cannot resolve VCS references")?
    {
        counterpart("VCS reference", vcs.root(), path.as_std_path())?;
    }
    if matches!(scope, lintpile_vcs::ChangeScope::WorkingTree) {
        for path in vcs
            .working_excludes()
            .context("cannot resolve VCS exclusion policy")?
        {
            counterpart("VCS exclusion policy", vcs.root(), path.as_std_path())?;
        }
    }
    Ok(())
}

pub(super) fn check_outputs(
    report: Option<&Utf8Path>,
    baseline: Option<&Utf8Path>,
    trace: Option<&Utf8Path>,
    project: &lintpile_runner::Prepared,
    inputs: SelectedInputs<'_>,
) -> Result<()> {
    let telemetry = project.cfg.telemetry.enabled_sink();
    Artifacts {
        report,
        baseline: baseline.or(project.baseline_path.as_deref()),
        telemetry,
        trace,
    }
    .require_distinct()?;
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
        let identity = Identity::inspect(path.as_std_path())
            .with_context(|| format!("cannot inspect {role} `{path}`"))?;
        outputs.push((role, path, identity));
    }
    if outputs.is_empty() {
        return Ok(());
    }
    let compare = |kind: &str, working: &Path, input: &Identity<'_>| -> Result<()> {
        for (role, path, output) in &outputs {
            ensure!(!output.aliases(input), "{role} `{path}` may overwrite the working copy of {kind} `{}`; choose a separate file", working.display());
        }
        Ok(())
    };
    let counterpart = |kind: &str, root: &Utf8Path, path: &Path| -> Result<()> {
        let working = root.as_std_path().join(path);
        // None of these writers creates directories. A staged parent may
        // be absent on disk, with no existing or creatable file inside.
        if let Some(parent) = working.parent()
            && !parent.try_exists()?
        {
            return Ok(());
        }
        let input = Identity::inspect(&working).with_context(|| {
            format!("cannot inspect working path of {kind} `{}`", path.display())
        })?;
        compare(kind, &working, &input)
    };
    // A fresh destination cannot alias existing files. Still check the
    // index, refs and staged entries, which can reserve absent names.
    let overwrites = outputs
        .iter()
        .any(|(_, _, id)| matches!(id, Identity::Existing(_)));
    if let Some(scope) = &project.options.change_scope {
        check_vcs_inputs(project.vcs.as_ref(), scope, overwrites, counterpart)?;
    }
    // Staged config identities are repository-relative, even for nested
    // projects. Disk config identities are already absolute.
    for source in &project.cfg.config_files {
        counterpart("config", project.vcs.root(), source.as_std_path())?;
    }
    for source in &project.target_files {
        counterpart("target evidence", &project.root, source.as_std_path())?;
    }
    for linter in project.engine.linters() {
        for source in linter.policy_files() {
            counterpart("rule policy", &project.root, source)?;
        }
    }
    match inputs {
        SelectedInputs::Staged(snapshot) => {
            for relative in snapshot.staged_paths() {
                counterpart("staged input", &project.root, relative.as_std_path())?;
            }
        }
        SelectedInputs::Working(paths) => {
            if overwrites {
                for path in paths {
                    if let Some(input) = selected_file(path)
                        .with_context(|| format!("cannot inspect selected input `{path}`"))?
                    {
                        compare(
                            "selected input",
                            path.as_std_path(),
                            &Identity::Existing(input),
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

// A selected link may be dangling or point to a non-file. Only a live
// regular file can match an existing writer. Never open a pipe to compare it.
fn selected_file(path: &Utf8Path) -> io::Result<Option<Handle>> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => Handle::from_path(path).map(Some),
        Ok(_) => Ok(None),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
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

fn distinct(role: &str, path: &Utf8Path, other: &str, candidate: &Utf8Path) -> Result<()> {
    let context = || format!("cannot compare {role} `{path}` with {other} `{candidate}`");
    let a = Identity::inspect(path.as_std_path()).with_context(context)?;
    let b = Identity::inspect(candidate.as_std_path()).with_context(context)?;
    ensure!(
        !a.aliases(&b),
        "{role} `{path}` may conflict with {other} `{candidate}`; choose separate files"
    );
    Ok(())
}

/// Exclusive creation protects existing inputs before policy discovery. Also
/// reject shared fresh names before either requested output is opened.
pub(super) fn init_tracing(cli: &super::Cli) -> Result<lintpile_telemetry::TelemetryGuard> {
    use super::Commands;
    if let Some(trace) = cli.trace_perf.as_deref() {
        let prepare = |path: &Utf8Path| -> Result<()> {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).with_context(|| format!("cannot prepare `{path}`"))?;
            }
            Ok(())
        };
        prepare(trace)?;
        let check = |role, output: Option<&Utf8Path>| -> Result<()> {
            if let Some(path) = output {
                distinct("--trace-perf", trace, role, path)?;
            }
            Ok(())
        };
        match &cli.command {
            Commands::Check(args) => {
                check("--output", args.output.as_deref())?;
                check("--write-baseline", args.write_baseline.as_deref())?;
            }
            Commands::Schema { output } => {
                if let Some(path) = output {
                    prepare(path)?;
                    check("--output", Some(path))?;
                }
            }
            Commands::Init { .. } => check(
                "init",
                Some(Utf8Path::new(lintpile_core::LintpileConfig::FILE_NAME)),
            )?,
            Commands::BaselineDiff(args) => {
                check("--write-ratchet", args.write_ratchet.as_deref())?;
            }
            Commands::Corpus(args) => {
                if let Some(path) = args.snapshot.as_deref() {
                    prepare(path)?;
                    check("--snapshot", Some(path))?;
                }
            }
            Commands::TraceSummary { trace_file, .. } => check("trace-summary", Some(trace_file))?,
            Commands::Context
            | Commands::Fix(_)
            | Commands::Rules { .. }
            | Commands::Explain { .. }
            | Commands::LintRules { .. }
            | Commands::TestRules { .. }
            | Commands::SuppressionDiff(_) => {}
        }
    }
    lintpile_telemetry::init_tracing(cli.verbose, cli.trace_perf.as_deref())
}

#[test]
fn non_file_targets_are_not_opened_for_identity() -> io::Result<()> {
    // A directory exercises the same refusal as a FIFO without risking a blocking open.
    assert!(selected_file(Utf8Path::new("."))?.is_none());
    Ok(())
}
