//! Check trusted saved projects with the umbrella CLI's stock packs.
//! Pin a workspace revision. No process arguments, rule environment overrides,
//! tracing initialization, report writes or telemetry flushes.
//!
//! ```no_run
//! let report = lintpile::Check::new("/absolute/project")
//!     .paths(["Source/Hero.cpp"])?
//!     .run()?;
//! if report.metrics.enforcement == lintpile::Enforcement::Block {
//!     // Policy blocked the run. Execution errors instead propagate via ?.
//! }
//! # Ok::<(), lintpile::Error>(())
//! ```
mod stock;
pub use lintpile_core::observation::{Observation, Skip};
pub use stock::stock_linters;

pub use anyhow::Error;
use anyhow::{ensure, Result};
use camino::Utf8PathBuf;
pub use lintpile_core::{Diagnostic, FixWithheld, Severity, VcsSetting};
pub use lintpile_runner::{Advisories, Advisory, Gate};
use lintpile_runner::{Invocation, Options, Selection};
pub use lintpile_telemetry::{Enforcement, RuleOccurrences, RunMetrics, SourceCoverage};
pub use lintpile_vcs::ChangeScope;

/// Owned results. Inspect both `metrics.enforcement` and `metrics.source_coverage`.
#[derive(Debug)]
pub struct Report {
    pub diagnostics: Vec<Diagnostic>,
    pub metrics: RunMetrics,
    pub advisories: Advisories,
    pub unregistered_overrides: Vec<String>,
}

/// Saved inputs only. No fixes. Cache writes and VCS commands require opt-in.
#[must_use]
pub struct Check {
    cwd: Utf8PathBuf,
    config: Option<Utf8PathBuf>,
    selection: Selection,
    vcs: VcsSetting,
    gate: Gate,
    options: Options,
}

impl Check {
    /// Start from an absolute invocation directory, not necessarily the config root.
    pub fn new(cwd: impl Into<Utf8PathBuf>) -> Self {
        Self {
            cwd: cwd.into(),
            config: None,
            selection: Selection::Workspace,
            vcs: VcsSetting::None,
            gate: Gate::default(),
            options: Options::default(),
        }
    }

    /// Select explicit targets relative to the invocation directory.
    pub fn paths(
        mut self,
        paths: impl IntoIterator<Item = impl Into<Utf8PathBuf>>,
    ) -> Result<Self> {
        ensure!(
            matches!(self.selection, Selection::Workspace),
            "scope already selected"
        );
        let paths: Vec<_> = paths.into_iter().map(Into::into).collect();
        lintpile_runner::validate_paths(&paths)?;
        self.selection = Selection::Paths(paths);
        Ok(self)
    }

    /// Opt in to a VCS provider and restrict analysis to its change set.
    pub fn changes(mut self, provider: VcsSetting, scope: ChangeScope) -> Result<Self> {
        ensure!(
            matches!(self.selection, Selection::Workspace),
            "scope already selected"
        );
        ensure!(
            provider != VcsSetting::None,
            "changes require a VCS provider"
        );
        self.selection = Selection::Changes(scope);
        self.vcs = provider;
        Ok(self)
    }

    /// Select explicit policy instead of discovering it from the project.
    pub fn config(mut self, path: impl Into<Utf8PathBuf>) -> Self {
        self.config = Some(path.into());
        self
    }

    /// Override the project gate, not diagnostic severities.
    pub fn gate(mut self, gate: Gate) -> Self {
        self.gate = gate;
        self
    }

    /// Allow the project cache to read and write on disk.
    pub fn allow_cache(mut self) -> Self {
        self.options.allow_cache = true;
        self
    }

    pub fn run(self) -> Result<Report> {
        Ok(self.execute(None)?.0)
    }

    /// Watch one file-local rule without changing scope. Use a project-relative path.
    /// Currently YAML rules report decisions. Cannot be combined with `allow_cache`.
    pub fn observe(
        self,
        path: impl Into<Utf8PathBuf>,
        rule: impl Into<String>,
    ) -> Result<(Report, Observation)> {
        ensure!(
            !self.options.allow_cache,
            "rule observation requires an uncached check"
        );
        let (report, observation) = self.execute(Some((path.into(), rule.into())))?;
        Ok((report, observation.unwrap_or(Observation::Unavailable)))
    }

    fn execute(
        self,
        watch: Option<(Utf8PathBuf, String)>,
    ) -> Result<(Report, Option<Observation>)> {
        let mut unregistered_overrides = Vec::new();
        let mut project = lintpile_runner::prepare(
            Invocation {
                cwd: &self.cwd,
                config: self.config.as_deref(),
                selection: self.selection,
                vcs: Some(self.vcs),
            },
            self.options,
            |_| Ok(()),
            |root, cfg| {
                let packs = stock::assemble(root, cfg)?;
                lintpile_runner::require_yaml(cfg, &packs, false)?;
                unregistered_overrides = lintpile_runner::rule_overrides(cfg, &packs)
                    .1
                    .into_iter()
                    .cloned()
                    .collect();
                Ok(packs)
            },
        )?;
        if let Some((path, id)) = watch {
            project.engine.watch_rule(path, id);
        }
        let checked = project.check_with_preflight(self.gate, |_, _| Ok(()))?;
        Ok((
            Report {
                diagnostics: checked.result.diagnostics,
                metrics: checked.result.metrics,
                advisories: checked.advisories,
                unregistered_overrides,
            },
            checked.result.observation,
        ))
    }
}
