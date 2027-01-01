//! Project preparation and policy for hosts supplying a pack factory.
//! No process argument parsing, global tracing, telemetry flushes or report writes.
pub mod context;
mod gate;
pub use gate::{Advisories, Advisory, Gate};

use anyhow::{bail, ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{Baseline, Linter, LintpileConfig, VcsSetting};
use lintpile_engine::{Engine, RunOptions, RunResult};
use lintpile_vcs::{detect_provider, ChangeScope};

/// Don't silently skip required project overlays in a reduced build.
pub fn require_yaml(
    cfg: &LintpileConfig,
    linters: &[Box<dyn Linter>],
    requested: bool,
) -> Result<()> {
    ensure!(
        (!requested && cfg.linters.yaml.required_rule_dirs.is_empty())
            || linters.iter().any(|l| l.name() == "yaml"),
        "YAML rule options require a build with the YAML linter enabled"
    );
    Ok(())
}

/// Return the catalog for spelling suggestions and unregistered override IDs.
/// Avoid materializing metadata when there are no overrides.
pub fn rule_overrides<'a>(
    cfg: &'a LintpileConfig,
    linters: &[Box<dyn Linter>],
) -> (std::collections::BTreeSet<String>, Vec<&'a String>) {
    if cfg.rules.is_empty() {
        return Default::default();
    }
    let registered: std::collections::BTreeSet<_> = linters
        .iter()
        .flat_map(|l| l.rules())
        .map(|r| r.id)
        .collect();
    let missing: Vec<_> = cfg
        .rules
        .keys()
        .filter(|id| !registered.contains(*id))
        .collect();
    (registered, missing)
}

/// An empty explicit request must never widen to the workspace.
pub fn validate_paths(paths: &[Utf8PathBuf]) -> Result<()> {
    ensure!(
        !paths.is_empty() && paths.iter().all(|p| !p.as_str().is_empty()),
        "explicit path selection is empty"
    );
    Ok(())
}

/// Whole-project analysis must be explicit; an empty Paths request is invalid.
pub enum Selection {
    Workspace,
    Paths(Vec<Utf8PathBuf>),
    Changes(ChangeScope),
}

/// Resolve paths from an existing absolute directory, without changing the host process.
/// None for vcs honors project settings. Use `VcsSetting::None` for filesystem only.
pub struct Invocation<'a> {
    pub cwd: &'a Utf8Path,
    pub config: Option<&'a Utf8Path>,
    pub vcs: Option<VcsSetting>,
    pub selection: Selection,
}

#[derive(Default)]
pub struct Options {
    pub allow_cache: bool,
    pub baseline: Option<Utf8PathBuf>,
    pub record_provenance: bool,
}

pub struct Prepared {
    pub cfg: LintpileConfig,
    pub root: Utf8PathBuf,
    pub vcs: Box<dyn lintpile_vcs::VcsProvider>,
    pub engine: Engine,
    pub options: RunOptions,
    /// Working path of the active baseline, even when read from staged policy.
    pub baseline_path: Option<Utf8PathBuf>,
    /// Working paths of files consulted for engine target detection.
    pub target_files: Vec<Utf8PathBuf>,
    // Keep staged rules and baseline alive through rendering.
    _policy: Option<lintpile_vcs::Snapshot>,
}

pub struct Checked {
    pub project: Prepared,
    /// The sole evaluated enforcement value is in result.metrics.
    pub result: RunResult,
    pub advisories: Advisories,
}

/// Check saved inputs. Policy blocks are successful runs; only execution errors fail.
/// The host controls extra configuration and pack registration. Cache writes are opt-in.
pub fn check(
    invocation: Invocation<'_>,
    options: Options,
    gate: Gate,
    configure: impl FnOnce(&mut LintpileConfig) -> Result<()>,
    build_linters: impl FnOnce(&Utf8Path, &LintpileConfig) -> Result<Vec<Box<dyn Linter>>>,
) -> Result<Checked> {
    check_with_preflight(
        invocation,
        options,
        gate,
        configure,
        build_linters,
        |_, _| Ok(()),
    )
}

/// Check with host validation of the resolved policy and exact input selection.
pub fn check_with_preflight(
    invocation: Invocation<'_>,
    options: Options,
    gate: Gate,
    configure: impl FnOnce(&mut LintpileConfig) -> Result<()>,
    build_linters: impl FnOnce(&Utf8Path, &LintpileConfig) -> Result<Vec<Box<dyn Linter>>>,
    preflight: impl FnOnce(&Prepared, lintpile_engine::SelectedInputs<'_>) -> Result<()>,
) -> Result<Checked> {
    let project = prepare(invocation, options, configure, build_linters)?;
    project.check_with_preflight(gate, preflight)
}

impl Prepared {
    /// Evaluate the prepared check once, with the same gate as the high-level runner.
    pub fn check_with_preflight(
        self,
        gate: Gate,
        preflight: impl FnOnce(&Prepared, lintpile_engine::SelectedInputs<'_>) -> Result<()>,
    ) -> Result<Checked> {
        let project = self;
        let mut result = project.engine.run_with_preflight(
            &project.root,
            &project.cfg,
            project.vcs.as_ref(),
            &project.options,
            |inputs| preflight(&project, inputs),
        )?;
        let (enforcement, advisories) = gate.evaluate(
            &project.cfg.policy,
            &result.diagnostics,
            result.metrics.source_coverage.incomplete(),
        );
        result.metrics.enforcement = enforcement;
        Ok(Checked {
            project,
            result,
            advisories,
        })
    }
}

/// Lower-level preparation shared by checks and the CLI fix path.
pub fn prepare(
    invocation: Invocation<'_>,
    options: Options,
    configure: impl FnOnce(&mut LintpileConfig) -> Result<()>,
    build_linters: impl FnOnce(&Utf8Path, &LintpileConfig) -> Result<Vec<Box<dyn Linter>>>,
) -> Result<Prepared> {
    let Invocation {
        cwd,
        config,
        vcs,
        selection,
    } = invocation;
    ensure!(
        cwd.is_absolute() && cwd.is_dir(),
        "expected an existing absolute invocation directory: {cwd}"
    );
    let (paths, change_scope) = match selection {
        Selection::Workspace => (vec![], None),
        Selection::Paths(paths) => {
            validate_paths(&paths)?;
            (paths, None)
        }
        Selection::Changes(scope) => (vec![], Some(scope)),
    };
    let staged = matches!(change_scope, Some(ChangeScope::Staged));
    let Discovery {
        mut cfg,
        mut root,
        proposed,
    } = discover(cwd, config, vcs, staged)?;
    let policy = proposed.as_ref().map(|view| &view.policy);
    configure(&mut cfg)?;
    let context = context::apply(policy.map_or(&root, |view| &view.root), &mut cfg);
    let mut target_files = context.inputs;
    if let Some(view) = policy {
        // Only paths in the policy extract map back to the working project.
        for path in &mut target_files {
            if let Ok(relative) = path.strip_prefix(&view.root) {
                *path = root.join(relative);
            }
        }
    }
    if !paths.is_empty()
        && let Ok(relative) = root.strip_prefix(cwd)
        && relative.starts_with("..")
    {
        // Match the spelling of explicit targets when the config is above cwd.
        root = from_invocation_dir(cwd, relative)?;
    }
    let (vcs, policy, submission) = match proposed {
        Some(view) => (
            view.provider,
            Some(view.policy),
            Some(std::sync::Arc::new(view.submission)),
        ),
        None => (
            detect_provider(&root, vcs.unwrap_or(cfg.workspace.vcs))?,
            None,
            None,
        ),
    };
    let policy_root = policy.as_ref().map_or(&root, |view| &view.root);
    let load = || build_linters(policy_root, &cfg);
    let linters = if options.allow_cache && !staged && cfg.workspace.cache {
        lintpile_engine::cache::with_executable_prefetch(load)
    } else {
        load()
    }?;
    lintpile_core::rule::rule_registry(&linters)?;
    let baseline_root = if options.baseline.is_some() {
        &root
    } else {
        policy_root
    };
    let baseline_path = options.baseline.or_else(|| cfg.workspace.baseline.clone());
    if options.record_provenance && baseline_path.is_some() {
        bail!("cannot use --write-baseline with an active baseline. Remove --baseline and unset workspace.baseline so the snapshot includes existing findings");
    }
    let baseline = baseline_path
        .as_ref()
        .map(|p| Baseline::load(&baseline_root.join(p)))
        .transpose()?;
    let options = RunOptions {
        unresolved_targets: context.unresolved_targets,
        paths: paths
            .iter()
            .map(|p| from_invocation_dir(cwd, p))
            .collect::<Result<_>>()?,
        change_scope,
        submission,
        baseline,
        no_cache: !options.allow_cache,
        record_provenance: options.record_provenance,
        ..RunOptions::default()
    };
    let baseline_path = baseline_path.map(|path| root.join(path));
    Ok(Prepared {
        baseline_path,
        target_files,
        cfg,
        root,
        vcs,
        engine: Engine::new(linters),
        options,
        _policy: policy,
    })
}

struct Discovery {
    cfg: LintpileConfig,
    root: Utf8PathBuf,
    proposed: Option<Proposed>,
}

// Never pair a staged policy with a different source inventory or provider.
struct Proposed {
    provider: Box<dyn lintpile_vcs::VcsProvider>,
    policy: lintpile_vcs::Snapshot,
    submission: lintpile_vcs::Submission,
}

fn discover(
    cwd: &Utf8Path,
    config: Option<&Utf8Path>,
    setting: Option<VcsSetting>,
    staged: bool,
) -> Result<Discovery> {
    // An explicit config is an intentional external policy. Otherwise discover
    // policy and file membership from a single immutable proposed inventory.
    if staged && config.is_none() {
        let vcs = detect_provider(cwd, setting.unwrap_or(VcsSetting::Auto))?;
        if vcs.staged_source() == lintpile_vcs::StagedSource::Exact {
            let input = vcs.submission()?;
            for dir in cwd.strip_prefix(vcs.root())?.ancestors() {
                let path = dir.join(LintpileConfig::FILE_NAME);
                if input.contains(&path) {
                    break;
                }
                if !input.changes().contains_key(&path) && vcs.root().join(&path).is_file() {
                    bail!(
                        "untracked policy {path}: stage it or select it explicitly with --config"
                    );
                }
            }
            let (cfg, root) = input.config(cwd)?;
            if setting.is_none()
                && !matches!(cfg.workspace.vcs, VcsSetting::Auto)
                && cfg.workspace.vcs != vcs.kind()
            {
                bail!("proposed configuration selects another VCS, specify --vcs explicitly");
            }
            let policy = proposed_policy(&input, vcs.root(), &root, &cfg)?;
            return Ok(Discovery {
                cfg,
                root,
                proposed: Some(Proposed {
                    provider: vcs,
                    policy,
                    submission: input,
                }),
            });
        }
    }
    let (cfg, root) = load_base_config(cwd, config)?;
    Ok(Discovery {
        cfg,
        root,
        proposed: None,
    })
}

pub fn load_base_config(
    cwd: &Utf8Path,
    config: Option<&Utf8Path>,
) -> Result<(LintpileConfig, Utf8PathBuf)> {
    let (cfg, cfg_path) = LintpileConfig::load(cwd, config)?;
    let root = cfg_path
        .as_deref()
        .and_then(Utf8Path::parent)
        .filter(|p| !p.as_str().is_empty())
        .map_or_else(|| cwd.to_path_buf(), Utf8Path::to_path_buf);
    Ok((cfg, root))
}

fn proposed_policy(
    input: &lintpile_vcs::Submission,
    provider_root: &Utf8Path,
    project: &Utf8Path,
    cfg: &LintpileConfig,
) -> Result<lintpile_vcs::Snapshot> {
    let prefix = project.strip_prefix(provider_root)?;
    let yaml = &cfg.linters.yaml;
    for path in yaml.rule_dirs.iter().chain(cfg.workspace.baseline.iter()) {
        if path.is_absolute()
            || path
                .components()
                .any(|c| c == camino::Utf8Component::ParentDir)
        {
            bail!(
                "policy path {path} outside proposed project, select external policy with --config"
            );
        }
    }
    // Inventory names are project-relative without a leading `./`. Compare
    // components after validation; never resolve policy against the checkout.
    let baseline = cfg.workspace.baseline.as_deref().map(without_current_dir);
    let rule_dirs: Vec<_> = yaml
        .rule_dirs
        .iter()
        .map(|dir| without_current_dir(dir))
        .collect();
    let selected = input
        .inventory()
        .filter_map(|p| p.strip_prefix(prefix).ok())
        .filter(|p| {
            baseline == Some(*p)
                || (yaml.enabled
                    && rule_dirs.iter().any(|dir| p.starts_with(dir))
                    && lintpile_core::rule_sources::is_yaml(p.as_std_path()))
                || (cfg.workspace.detect_targets && context::is_input(p))
        });
    input
        .extract(project, selected)
        .context("extract staged policy")
}

fn without_current_dir(path: &Utf8Path) -> &Utf8Path {
    path.strip_prefix(".").unwrap_or(path)
}

// Only collapse leading dot components against the known working directory.
// Resolving `link/..` lexically or canonicalizing a final symlink could select
// a different file. Leave inspection of the target itself to the engine.
fn from_invocation_dir(mut cwd: &Utf8Path, path: &Utf8Path) -> Result<Utf8PathBuf> {
    if path.is_absolute() {
        return Ok(path.to_owned());
    }
    let mut rest = without_current_dir(path);
    while let Ok(tail) = rest.strip_prefix("..") {
        cwd = cwd.parent().unwrap_or(cwd);
        rest = tail;
    }
    // Windows rooted and drive-relative paths can replace the join base.
    if rest.has_root()
        || matches!(
            rest.components().next(),
            Some(camino::Utf8Component::Prefix(_))
        )
    {
        bail!("expected an absolute or working-directory-relative path: {path}");
    }
    if rest.as_str().is_empty() {
        return Ok(cwd.to_owned());
    }
    Ok(cwd.join(rest))
}

#[cfg(windows)]
#[test]
fn refuse_partially_qualified_windows_targets() {
    let cwd = Utf8Path::new(r"C:\project\sub");
    for path in [r"C:example.py", r"\example.py", r".\D:example.py"] {
        assert!(from_invocation_dir(cwd, Utf8Path::new(path)).is_err());
    }
}
