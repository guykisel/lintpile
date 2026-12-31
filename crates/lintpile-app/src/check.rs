//! Check-only configuration, write preflight and report delivery.
use std::process::ExitCode;

use anyhow::Result;
use camino::Utf8Path;
use lintpile_core::{Linter, LintpileConfig, OutputFormat};
use lintpile_output::render_report;
use lintpile_runner::{Checked, Options};
use lintpile_telemetry::Enforcement;

use super::{baseline, destination, gate, CheckArgs, RuleOptions};

pub(super) fn run<F>(
    cwd: &Utf8Path,
    options: &RuleOptions,
    args: CheckArgs,
    trace: Option<&Utf8Path>,
    build_linters: &F,
) -> Result<ExitCode>
where
    F: Fn(&Utf8Path, &LintpileConfig) -> Result<Vec<Box<dyn Linter>>>,
{
    let Checked {
        project,
        result,
        advisories,
    } = lintpile_runner::check_with_preflight(
        args.scope.invocation(cwd, options, args.changelist)?,
        Options {
            allow_cache: !args.no_cache,
            baseline: args.baseline,
            record_provenance: args.write_baseline.is_some(),
        },
        args.gate.into(),
        |cfg| {
            options.apply(cwd, cfg)?;
            if args.no_telemetry {
                cfg.telemetry.enabled = false;
            }
            Ok(())
        },
        build_linters,
        |project, inputs| {
            destination::check_outputs(
                args.output.as_deref(),
                args.write_baseline.as_deref(),
                trace,
                project,
                inputs,
            )
        },
    )?;
    let cfg = &project.cfg;
    result.metrics.flush_if_enabled(&cfg.telemetry)?;

    if let Some(write_path) = args.write_baseline {
        let base = baseline::Snapshot::try_from(&result)?;
        base.save(&write_path)?;
        eprintln!(
            "Wrote baseline with {} fingerprint(s) to `{write_path}`",
            base.fingerprint_count()
        );
    }

    let format = args.format.map_or(cfg.output.format, Into::into);
    let rules = project.engine.all_rules();
    let mut writer = destination::open_report(args.output.as_deref())?;
    render_report(
        &mut writer,
        format,
        result
            .snapshot
            .as_ref()
            .map_or(project.root.as_path(), |view| view.root.as_path()),
        &rules,
        &result.diagnostics,
        &result.metrics,
        args.stats,
    )?;

    if format == OutputFormat::Human {
        gate::write_advisories(&advisories, &mut writer)?;
    }
    Ok(ExitCode::from(u8::from(
        result.metrics.enforcement == Enforcement::Block,
    )))
}
