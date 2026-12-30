mod baseline;
mod baseline_diff;
pub mod corpus;
mod destination;
mod gate;
mod rule_overrides;
#[cfg(test)]
mod site_commands;
mod suggestion;
mod suppression_diff;
pub mod trace_summary;

use std::env;
use std::fs;
use std::io::{self, Write};
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use lintpile_core::rule::rule_registry;
use lintpile_core::{Linter, LintpileConfig, OutputFormat, Severity, VcsSetting};
use lintpile_engine::rule_tests::run_inline_rule_dirs;
use lintpile_engine::Engine;
use lintpile_output::render_report;
use lintpile_runner::{context, Checked, Invocation, Options, Selection};
use lintpile_telemetry::Enforcement;
use lintpile_vcs::{detect_provider, ChangeScope};

/// Metadata describing an umbrella or standalone lintpile CLI binary.
#[derive(Debug, Clone, Copy)]
pub struct AppSpec {
    pub name: &'static str,
    pub about: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Args)]
struct RuleOptions {
    /// Path to an explicit `lintpile.toml` config file.
    #[arg(long, global = true, env = "LINTPILE_CONFIG")]
    config: Option<Utf8PathBuf>,

    /// Add a YAML directory (repeatable), after config and `LINTPILE_RULE_DIRS`.
    #[arg(long, global = true, value_name = "DIR")]
    rule_dir: Vec<Utf8PathBuf>,

    /// Add a YAML rule file (repeatable), after all directories.
    #[arg(long, global = true, value_name = "FILE")]
    rule: Vec<Utf8PathBuf>,

    /// Skip the embedded YAML rule packs.
    #[arg(long, global = true)]
    no_builtin_rules: bool,

    /// Reject unregistered [rules] overrides instead of warning when loading a rule catalog.
    #[arg(long, global = true)]
    strict_rule_ids: bool,
}

impl RuleOptions {
    fn apply(&self, cwd: &Utf8Path, cfg: &mut LintpileConfig) -> Result<()> {
        let yaml = &mut cfg.linters.yaml;
        if self.no_builtin_rules {
            yaml.use_builtins = false;
        }
        let mut add_dir = |dir: &Utf8Path, source: &str| -> Result<()> {
            let path = cwd.join(dir);
            if dir.as_str().is_empty() || !path.is_dir() {
                bail!("{source}: expected an existing rule directory: '{dir}'");
            }
            yaml.rule_dirs.push(path);
            Ok(())
        };
        if let Some(paths) = env::var_os("LINTPILE_RULE_DIRS").filter(|s| !s.is_empty()) {
            for dir in env::split_paths(&paths) {
                let dir =
                    Utf8PathBuf::try_from(dir).context("invalid UTF-8 in LINTPILE_RULE_DIRS")?;
                add_dir(&dir, "LINTPILE_RULE_DIRS")?;
            }
        }
        for dir in &self.rule_dir {
            add_dir(dir, "--rule-dir")?;
        }
        for file in &self.rule {
            let path = cwd.join(file);
            if !path.is_file() || !lintpile_core::rule_sources::is_yaml(path.as_std_path()) {
                bail!("--rule: expected an existing .yaml or .yml file: '{file}'");
            }
            yaml.rule_dirs.push(path);
        }
        Ok(())
    }
}

#[derive(Debug, Parser)]
struct Cli {
    #[command(flatten)]
    rules: RuleOptions,

    /// Enable verbose debug logging on stderr.
    #[arg(short, long, global = true)]
    verbose: bool,

    /// Export a Perfetto / Chrome trace to a new file. Existing paths are refused.
    #[arg(long, global = true, value_name = "FILE")]
    trace_perf: Option<Utf8PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Compare diagnostic snapshots by occurrence and optionally propose a smaller baseline.
    BaselineDiff(baseline_diff::DiffArgs),
    /// Review new suppression grants and hidden findings in two snapshots of one file (JSON, built-ins only).
    SuppressionDiff(suppression_diff::Args),
    /// Print the host, selected VCS, project evidence and effective targets as JSON.
    Context,
    /// Run static analysis checks and report diagnostics.
    Check(CheckArgs),
    /// Run checks and apply automated fixes (safe fixes by default, bounded convergence).
    Fix(FixArgs),
    /// List all registered rules (optionally as JSON for agents).
    Rules {
        #[arg(short, long, default_value = "human")]
        format: SimpleFormat,
    },
    /// Show detailed metadata and guidance for a specific rule ID.
    Explain {
        /// Rule ID (e.g. `files/no-bom`, `arch/forbidden-dependency`, `smells/rust-dbg-macro`).
        rule_id: String,
        #[arg(short, long, default_value = "human")]
        format: SimpleFormat,
    },
    /// Summarize a Perfetto/Chrome `--trace-perf` JSON file into per-span latency metrics (agent-friendly).
    TraceSummary {
        /// Path to a trace JSON file written by `--trace-perf`.
        trace_file: Utf8PathBuf,
        #[arg(short, long, default_value = "human")]
        format: SimpleFormat,
    },
    /// Audit effective YAML rules and their inline fixture coverage.
    LintRules {
        /// Challenge YAML exclusions against inline assertions (extra rule compilations).
        #[arg(long)]
        exclusions: bool,
        #[arg(default_value = "rules")]
        dirs: Vec<Utf8PathBuf>,
        #[arg(short, long, default_value = "human")]
        format: SimpleFormat,
    },
    /// Run inline rule assertions and .fixed or .unchanged fixture tests.
    TestRules {
        #[arg(short, long, default_value = "human")]
        format: SimpleFormat,
        /// Directories containing rule test fixtures (defaults to `rules`).
        #[arg(default_value = "rules")]
        dirs: Vec<Utf8PathBuf>,
    },
    /// Run ecosystem/corpus regression & performance checks against GitHub repos or local projects (e.g. Unreal Lyra).
    Corpus(CorpusArgs),
    /// Emit JSON Schema for `lintpile.toml`.
    Schema {
        /// Write schema to a file instead of stdout.
        #[arg(short, long)]
        output: Option<Utf8PathBuf>,
    },
    /// Initialize a starter `lintpile.toml` in the current directory.
    Init {
        /// Overwrite existing `lintpile.toml`.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum SimpleFormat {
    Human,
    Json,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliFormat {
    Human,
    Agent,
    Sarif,
    Json,
    Github,
}

impl From<CliFormat> for OutputFormat {
    fn from(value: CliFormat) -> Self {
        match value {
            CliFormat::Human => Self::Human,
            CliFormat::Agent => Self::Agent,
            CliFormat::Sarif => Self::Sarif,
            CliFormat::Json => Self::Json,
            CliFormat::Github => Self::Github,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliVcs {
    Auto,
    Git,
    Perforce,
    Lore,
    None,
}

impl From<CliVcs> for VcsSetting {
    fn from(value: CliVcs) -> Self {
        match value {
            CliVcs::Auto => Self::Auto,
            CliVcs::Git => Self::Git,
            CliVcs::Perforce => Self::Perforce,
            CliVcs::Lore => Self::Lore,
            CliVcs::None => Self::None,
        }
    }
}

#[derive(Debug, Args)]
struct SharedScopeArgs {
    /// Files or directories relative to the current directory, or absolute paths.
    /// With no paths or VCS scope, analyze the workspace root.
    paths: Vec<Utf8PathBuf>,

    /// Only check working-tree modified/untracked files via VCS.
    #[arg(long, conflicts_with_all = ["staged", "since"])]
    changed: bool,

    /// Only check staged / pending-submit files via VCS.
    #[arg(long, conflicts_with_all = ["changed", "since"])]
    staged: bool,

    /// Only check files changed since the given VCS ref / changelist.
    #[arg(long, value_name = "REF", conflicts_with_all = ["changed", "staged"])]
    since: Option<String>,

    /// Override VCS detection (`auto`, `git`, `perforce`, `lore`, `none`).
    #[arg(long)]
    vcs: Option<CliVcs>,
}

#[derive(Debug, Args)]
struct CheckArgs {
    #[command(flatten)]
    scope: SharedScopeArgs,

    /// Check local files opened in one pending Perforce changelist (number or default).
    #[arg(long, value_name = "N|default", conflicts_with_all = ["changed", "staged", "since", "paths"])]
    changelist: Option<String>,

    /// Output format (`human`, `agent`, `sarif`, `json`, `github`).
    #[arg(short, long)]
    format: Option<CliFormat>,

    /// Write formatted report to a file instead of stdout.
    #[arg(short, long)]
    output: Option<Utf8PathBuf>,

    /// Suppress findings present in a baseline file.
    #[arg(long)]
    baseline: Option<Utf8PathBuf>,

    /// Record findings as JSON. Requires both --baseline and workspace.baseline to be unset.
    #[arg(long)]
    write_baseline: Option<Utf8PathBuf>,

    #[command(flatten)]
    gate: gate::GateArgs,

    /// Disable the incremental disk cache for this run.
    #[arg(long)]
    no_cache: bool,

    /// Do not append to the configured telemetry file. Does not disable --stats or caching.
    #[arg(long)]
    no_telemetry: bool,

    /// Print run telemetry and per-linter timing statistics.
    #[arg(long)]
    stats: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum FixFormat {
    Human,
    Agent,
}

#[derive(Debug, Args)]
#[allow(clippy::struct_excessive_bools)] // Independent CLI switches.
struct FixArgs {
    #[command(flatten)]
    scope: SharedScopeArgs,

    /// Also apply fixes classified as `unsafe`.
    #[arg(long)]
    unsafe_fixes: bool,

    /// Show what would be fixed without modifying files.
    #[arg(long)]
    dry_run: bool,

    /// Preview a unified diff without writing files. Implies --dry-run.
    #[arg(long)]
    diff: bool,

    /// Agent output includes unified diffs during dry runs.
    #[arg(long, value_enum, default_value = "human")]
    format: FixFormat,

    /// Print run telemetry statistics.
    #[arg(long)]
    stats: bool,
}

#[derive(Debug, Args)]
struct CorpusArgs {
    /// Path to corpus manifest TOML file.
    #[arg(long, default_value = "corpus/manifest.toml")]
    manifest: Utf8PathBuf,

    /// Run only the named target(s) from the manifest.
    #[arg(long)]
    only: Vec<String>,

    /// Save run metrics to a new JSON file. Existing files are never replaced.
    #[arg(long)]
    snapshot: Option<Utf8PathBuf>,

    /// Compare diagnostic counts against a previously saved JSON snapshot.
    #[arg(long)]
    compare: Option<Utf8PathBuf>,
}

/// Runs a complete, standardized lintpile CLI for either the umbrella `lintpile` binary or any
/// standalone linter binary (`lintpile-files`, `lintpile-arch`, etc.).
pub fn run_app<F>(spec: AppSpec, build_linters: F) -> ExitCode
where
    F: Fn(&Utf8Path, &LintpileConfig) -> Result<Vec<Box<dyn Linter>>>,
{
    let cmd = Cli::command()
        .name(spec.name)
        .about(spec.about)
        .version(spec.version);
    let matches = cmd.get_matches();
    let cli = match Cli::from_arg_matches(&matches) {
        Ok(c) => c,
        Err(err) => {
            let _ = err.print();
            return ExitCode::from(2);
        }
    };

    let _telemetry_guard = match destination::init_tracing(&cli) {
        Ok(g) => g,
        Err(err) => {
            eprintln!("{} telemetry init error: {err:#}", spec.name);
            return ExitCode::from(2);
        }
    };

    let result = dispatch(cli, &build_linters);
    match result {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{} error: {err:#}", spec.name);
            ExitCode::from(2)
        }
    }
}

fn dispatch<F>(cli: Cli, build_linters: &F) -> Result<ExitCode>
where
    F: Fn(&Utf8Path, &LintpileConfig) -> Result<Vec<Box<dyn Linter>>>,
{
    let cwd = Utf8PathBuf::try_from(env::current_dir()?)
        .context("current working directory is not valid UTF-8")?;
    let cfg_arg = &cli.rules;
    let build_linters = &|root: &Utf8Path, cfg: &LintpileConfig| {
        let linters = build_linters(root, cfg)?;
        let requested_yaml = !cfg_arg.rule_dir.is_empty()
            || !cfg_arg.rule.is_empty()
            || cfg_arg.no_builtin_rules
            || env::var_os("LINTPILE_RULE_DIRS").is_some_and(|paths| !paths.is_empty());
        lintpile_runner::require_yaml(cfg, &linters, requested_yaml)?;
        rule_overrides::validate(cfg, &linters, cfg_arg.strict_rule_ids)?;
        Ok(linters)
    };

    let trace = cli.trace_perf.as_deref();
    match cli.command {
        Commands::BaselineDiff(args) => baseline_diff::run(args),
        Commands::SuppressionDiff(args) => {
            let config = suppression_diff::fixed_policy(cfg_arg)?;
            let linters = build_linters(&cwd, &config)?;
            rule_registry(&linters)?;
            suppression_diff::run(&args, &config, &linters)
        }
        Commands::Context => {
            let (mut cfg, root) = load_base_config(&cwd, cfg_arg)?;
            let project = context::apply(&root, &mut cfg);
            let vcs = detect_provider(&root, cfg.workspace.vcs)?;
            let report = serde_json::json!({
                "host_os": env::consts::OS,
                "host_arch": env::consts::ARCH,
                "vcs": vcs.kind(),
                "detect_targets": cfg.workspace.detect_targets,
                "project": project,
                "targets": cfg.targets,
            });
            println!("{}", serde_json::to_string_pretty(&report)?);
            Ok(ExitCode::SUCCESS)
        }
        Commands::Init { force } => cmd_init(&cwd, force),
        Commands::Schema { output } => cmd_schema(output.as_deref()),
        Commands::Rules { format } => cmd_rules(&cwd, cfg_arg, format, build_linters),
        Commands::Explain { rule_id, format } => {
            cmd_explain(&cwd, cfg_arg, &rule_id, format, build_linters)
        }
        Commands::TraceSummary { trace_file, format } => cmd_trace_summary(&trace_file, format),
        Commands::TestRules { dirs, format } => {
            cmd_test_rules(&cwd, cfg_arg, &dirs, format, build_linters)
        }
        Commands::LintRules {
            dirs,
            format,
            exclusions,
        } => {
            let (cfg, root) = load_config_and_root(&cwd, cfg_arg)?;
            let dirs = fixture_dirs(&root, &dirs);
            let report = match build_linters(&root, &cfg) {
                Ok(linters) if exclusions => {
                    lintpile_engine::rule_tests::audit_with_exclusions(&dirs, &linters, &cfg)?
                }
                Ok(linters) => lintpile_engine::rule_tests::audit_rule_dirs(&dirs, &linters, &cfg)?,
                Err(error) => {
                    lintpile_engine::rule_tests::AuditReport::duplicate(&error.downcast()?)
                }
            };
            write_rule_report("rule audit", |out| {
                match format {
                    SimpleFormat::Json => {
                        writeln!(out, "{}", serde_json::to_string_pretty(&report)?)?;
                    }
                    SimpleFormat::Human => {
                        for f in &report.findings {
                            let id = f.rule_id.as_deref().unwrap_or("");
                            let origin = report
                                .rules
                                .get(id)
                                .map_or_else(String::new, |r| r.origins.join(" -> "));
                            let path = f.fixture.as_deref().unwrap_or(&origin);
                            let location = f
                                .line
                                .map_or_else(|| path.to_owned(), |line| format!("{path}:{line}"));
                            writeln!(
                                out,
                                "{location} {} {} {id} {}",
                                f.severity.as_str(),
                                f.code,
                                f.message
                            )?;
                        }
                        writeln!(
                            out,
                            "{} YAML rules, {} fixtures, {} findings",
                            report.rules.len(),
                            report.fixtures,
                            report.findings.len()
                        )?;
                    }
                }
                Ok(())
            })?;
            Ok(ExitCode::from(u8::from(report.failed())))
        }
        Commands::Corpus(args) => cmd_corpus(&cwd, cfg_arg, args, build_linters),
        Commands::Check(args) => run_check(&cwd, cfg_arg, args, trace, build_linters),
        Commands::Fix(args) => {
            let agent = matches!(args.format, FixFormat::Agent);
            let dry_run = args.dry_run || args.diff;
            match run_fix(&cwd, cfg_arg, args, trace, build_linters) {
                Err(error) if agent => {
                    println!(
                        "{}",
                        serde_json::json!({
                            "schema_version":"lintpile.fix.v1", "dry_run":dry_run,
                            "files":[], "notices":[], "error":format!("{error:#}")
                        })
                    );
                    Ok(ExitCode::from(2))
                }
                result => result,
            }
        }
    }
}

fn cmd_init(cwd: &Utf8Path, force: bool) -> Result<ExitCode> {
    let target = cwd.join(LintpileConfig::FILE_NAME);
    if target.exists() && !force {
        bail!("`{target}` already exists (use `--force` to overwrite)");
    }
    let starter = toml::to_string_pretty(&LintpileConfig::default())?;
    fs::write(&target, starter)?;
    println!("Created `{target}`");
    Ok(ExitCode::SUCCESS)
}

fn cmd_schema(output: Option<&Utf8Path>) -> Result<ExitCode> {
    let schema = LintpileConfig::json_schema_pretty()?;
    if let Some(out) = output {
        if let Some(parent) = out.parent().filter(|p| !p.as_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        fs::write(out, format!("{schema}\n"))?;
        println!("Wrote JSON Schema to `{out}`");
    } else {
        println!("{schema}");
    }
    Ok(ExitCode::SUCCESS)
}

fn write_rule_report(
    label: &str,
    render: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<()> {
    let mut out = io::stdout().lock();
    if let Err(error) = render(&mut out).and_then(|()| out.flush())
        && error.kind() != io::ErrorKind::BrokenPipe
    {
        return Err(error).with_context(|| format!("failed to write {label} to stdout"));
    }
    Ok(())
}

fn cmd_rules<F>(
    cwd: &Utf8Path,
    options: &RuleOptions,
    format: SimpleFormat,
    build_linters: &F,
) -> Result<ExitCode>
where
    F: Fn(&Utf8Path, &LintpileConfig) -> Result<Vec<Box<dyn Linter>>>,
{
    let (cfg, root) = load_config_and_root(cwd, options)?;
    let rules: Vec<_> = rule_registry(&build_linters(&root, &cfg)?)?
        .into_values()
        .collect();
    write_rule_report("rule list", |out| {
        match format {
            SimpleFormat::Json => writeln!(out, "{}", serde_json::to_string_pretty(&rules)?)?,
            SimpleFormat::Human => {
                for rule in rules {
                    let fixable = if rule.fixable {
                        "fixable"
                    } else {
                        "hint/manual"
                    };
                    writeln!(
                        out,
                        "{:<34} [{:<7}] ({:<11}) {}",
                        rule.id,
                        rule.default_severity.as_str(),
                        fixable,
                        rule.description
                    )?;
                }
            }
        }
        Ok(())
    })?;
    Ok(ExitCode::SUCCESS)
}

fn cmd_explain<F>(
    cwd: &Utf8Path,
    options: &RuleOptions,
    rule_id: &str,
    format: SimpleFormat,
    build_linters: &F,
) -> Result<ExitCode>
where
    F: Fn(&Utf8Path, &LintpileConfig) -> Result<Vec<Box<dyn Linter>>>,
{
    let (cfg, root) = load_config_and_root(cwd, options)?;
    let linters = build_linters(&root, &cfg)?;
    let rules = rule_registry(&linters)?;
    let Some(rule) = rules.get(rule_id) else {
        let hint = suggestion::hint(rule_id, rules.keys().map(String::as_str));
        bail!("unknown rule `{rule_id}`{hint} (run `rules` to list registered rule IDs)");
    };
    let effective = cfg
        .effective_severity(&rule.id, rule.default_severity)
        .map_or("off", Severity::as_str);
    let origins = linters
        .iter()
        .filter(|linter| linter.name() == rule.linter)
        .flat_map(|linter| linter.audit_rules(&[]))
        .find(|audit| audit.id == rule.id)
        .map_or_default(|audit| audit.origins);
    write_rule_report("rule explanation", |out| {
        match format {
            SimpleFormat::Json => {
                let mut report = serde_json::to_value(rule)?;
                report["effective_severity"] = effective.into();
                report["origins"] = serde_json::json!(origins);
                writeln!(out, "{}", serde_json::to_string_pretty(&report)?)?;
            }
            SimpleFormat::Human => {
                writeln!(out, "Rule:        {}", rule.id)?;
                writeln!(out, "Effective:   {effective}")?;
                if let Some((winner, earlier)) = origins.split_last() {
                    writeln!(out, "Source:      {winner}")?;
                    for origin in earlier {
                        writeln!(out, "Replaces:    {origin}")?;
                    }
                }
                writeln!(out, "Name:        {}", rule.name)?;
                writeln!(out, "Linter:      {}", rule.linter)?;
                writeln!(out, "Category:    {}", rule.category.as_str())?;
                writeln!(out, "Confidence:  {}", rule.confidence.as_str())?;
                writeln!(out, "Severity:    {}", rule.default_severity.as_str())?;
                writeln!(out, "Fixable:     {}", rule.fixable)?;
                writeln!(out, "Tags:        {}", rule.tags.join(", "))?;
                writeln!(out, "Description: {}", rule.description)?;
                if let Some(url) = &rule.docs_url {
                    writeln!(out, "Docs:        {url}")?;
                }
            }
        }
        Ok(())
    })?;
    Ok(ExitCode::SUCCESS)
}

fn cmd_trace_summary(trace_file: &Utf8Path, format: SimpleFormat) -> Result<ExitCode> {
    let report = trace_summary::summarize_trace(trace_file)?;
    match format {
        SimpleFormat::Json => println!("{}", serde_json::to_string_pretty(&report)?),
        SimpleFormat::Human => {
            println!(
                "Trace `{}` ({} events):",
                report.trace_file, report.total_events
            );
            println!(
                "{:<32} {:>7} {:>10} {:>9} {:>9} {:>9}",
                "SPAN", "COUNT", "TOTAL(ms)", "AVG(ms)", "P95(ms)", "MAX(ms)"
            );
            println!("{}", "-".repeat(82));
            for s in &report.spans {
                println!(
                    "{:<32} {:>7} {:>10.3} {:>9.3} {:>9.3} {:>9.3}",
                    s.name, s.count, s.total_ms, s.avg_ms, s.p95_ms, s.max_ms
                );
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn fixture_dirs(root: &Utf8Path, dirs: &[Utf8PathBuf]) -> Vec<Utf8PathBuf> {
    dirs.iter().map(|dir| root.join(dir)).collect()
}

fn cmd_test_rules<F>(
    cwd: &Utf8Path,
    options: &RuleOptions,
    dirs: &[Utf8PathBuf],
    format: SimpleFormat,
    build_linters: &F,
) -> Result<ExitCode>
where
    F: Fn(&Utf8Path, &LintpileConfig) -> Result<Vec<Box<dyn Linter>>>,
{
    let (cfg, root) = load_config_and_root(cwd, options)?;
    let engine = Engine::new(build_linters(&root, &cfg)?);
    let paths = fixture_dirs(&root, dirs);
    if matches!(format, SimpleFormat::Json) {
        let details = lintpile_engine::rule_tests::run_inline_rule_dirs_detailed(
            &paths,
            engine.linters(),
            &cfg,
        )?;
        write_rule_report("rule test results", |out| {
            writeln!(out, "{}", serde_json::to_string_pretty(&details)?)
        })?;
        return Ok(if details.summary.passed() {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        });
    }
    let report = run_inline_rule_dirs(&paths, engine.linters(), &cfg)?;
    for fail in &report.failures {
        let loc = fail.line.map_or_else(
            || fail.fixture.to_string(),
            |l| format!("{}:{l}", fail.fixture),
        );
        eprintln!("FAIL {loc}: {}", fail.message);
    }
    write_rule_report("rule test summary", |out| {
        writeln!(out, "Rule tests: {} fixture(s), {} assertion(s), {} transformation(s), {} unchanged check(s), {} failure(s).",
            report.files_tested,
            report.assertions_checked,
            report.fixed_files_checked,
            report.unchanged_files_checked,
            report.failures.len()
        )
    })?;
    Ok(if report.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn cmd_corpus<F>(
    cwd: &Utf8Path,
    options: &RuleOptions,
    args: CorpusArgs,
    build_linters: &F,
) -> Result<ExitCode>
where
    F: Fn(&Utf8Path, &LintpileConfig) -> Result<Vec<Box<dyn Linter>>>,
{
    let (cfg, root) = load_base_config(cwd, options)?;
    let engine = Engine::new(build_linters(&root, &cfg)?);
    rule_registry(engine.linters())?;
    let manifest = if args.manifest.is_absolute() {
        args.manifest
    } else {
        root.join(args.manifest)
    };
    corpus::run_corpus(
        &root,
        &manifest,
        &args.only,
        args.snapshot.as_deref(),
        args.compare.as_deref(),
        &engine,
        &cfg,
    )?;
    Ok(ExitCode::SUCCESS)
}

fn run_check<F>(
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

fn run_fix<F>(
    cwd: &Utf8Path,
    options: &RuleOptions,
    args: FixArgs,
    trace: Option<&Utf8Path>,
    build_linters: &F,
) -> Result<ExitCode>
where
    F: Fn(&Utf8Path, &LintpileConfig) -> Result<Vec<Box<dyn Linter>>>,
{
    let mut project = lintpile_runner::prepare(
        args.scope.invocation(cwd, options, None)?,
        Options::default(),
        |cfg| options.apply(cwd, cfg),
        build_linters,
    )?;
    let cfg = &project.cfg;
    project.options.apply_fixes = true;
    project.options.unsafe_fixes = args.unsafe_fixes;
    project.options.dry_run = args.dry_run || args.diff;
    project.options.preview_diff =
        args.diff || (args.dry_run && matches!(args.format, FixFormat::Agent));
    let options = &project.options;
    let result = project.engine.run_with_preflight(
        &project.root,
        cfg,
        project.vcs.as_ref(),
        options,
        |inputs| {
            if options.dry_run {
                return Ok(());
            }
            destination::check_outputs(None, None, trace, &project, inputs)
        },
    )?;
    let refused = result
        .fix_notices
        .iter()
        .filter(|n| n.action == lintpile_engine::autofix::FixAction::Refused)
        .count();
    let telemetry_error = if options.dry_run {
        None
    } else {
        result.metrics.flush_if_enabled(&cfg.telemetry).err()
    };
    if matches!(args.format, FixFormat::Agent) {
        let files: Vec<_> = result
            .fix_summaries
            .iter()
            .map(|s| {
                serde_json::json!({
                    "file":s.rel_path, "edits":s.edits_applied, "passes":s.passes, "diff":s.diff,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::json!({
                "schema_version":"lintpile.fix.v1", "dry_run":options.dry_run,
                "summary":{"files":files.len(),"edits":result.metrics.fixes_applied,"refused":refused},
                "files":files, "notices":result.fix_notices,
                "stats":args.stats.then_some(&result.metrics),
                "error":telemetry_error.as_ref().map(ToString::to_string),
            })
        );
    } else {
        print_fix_summary(&result, options.dry_run, args.diff, refused);
        if args.stats {
            eprintln!("{}", serde_json::to_string_pretty(&result.metrics)?);
        }
        if let Some(error) = telemetry_error.as_ref() {
            eprintln!("{error:#}");
        }
    }
    Ok(if refused > 0 || telemetry_error.is_some() {
        ExitCode::from(2)
    } else {
        ExitCode::SUCCESS
    })
}

fn print_fix_summary(
    result: &lintpile_engine::RunResult,
    dry_run: bool,
    diff_only: bool,
    refused: usize,
) {
    for notice in &result.fix_notices {
        eprintln!(
            "{} {:?} ({:?}) {} {}",
            notice.file,
            notice.action,
            notice.reason,
            notice.rule_ids.join(", "),
            notice.message
        );
    }
    let verb = if dry_run { "Would apply" } else { "Applied" };
    for summary in &result.fix_summaries {
        if let Some(diff) = &summary.diff {
            print!("{diff}");
        } else {
            println!(
                "{verb} {} fix(es) in `{}` ({} pass(es))",
                summary.edits_applied, summary.rel_path, summary.passes
            );
        }
    }
    if !diff_only {
        if result.fix_summaries.is_empty() && refused == 0 {
            println!("No applicable fixes found.");
        } else {
            println!(
                "{verb} {} total fix(es) across {} file(s) in {}ms.",
                result.metrics.fixes_applied,
                result.fix_summaries.len(),
                result.metrics.total_duration_ms
            );
        }
    }
}

fn load_config_and_root(
    cwd: &Utf8Path,
    options: &RuleOptions,
) -> Result<(LintpileConfig, Utf8PathBuf)> {
    let (mut cfg, root) = load_base_config(cwd, options)?;
    context::apply(&root, &mut cfg);
    Ok((cfg, root))
}

fn load_base_config(
    cwd: &Utf8Path,
    options: &RuleOptions,
) -> Result<(LintpileConfig, Utf8PathBuf)> {
    let (mut cfg, root) = lintpile_runner::load_base_config(cwd, options.config.as_deref())?;
    options.apply(cwd, &mut cfg)?;
    Ok((cfg, root))
}

impl SharedScopeArgs {
    fn invocation<'a>(
        self,
        cwd: &'a Utf8Path,
        options: &'a RuleOptions,
        changelist: Option<String>,
    ) -> Result<Invocation<'a>> {
        let selection = match self.change_scope(changelist) {
            Some(scope) => {
                if !self.paths.is_empty() {
                    bail!("use either explicit paths or a VCS scope");
                }
                Selection::Changes(scope)
            }
            None if self.paths.is_empty() => Selection::Workspace,
            None => Selection::Paths(self.paths),
        };
        Ok(Invocation {
            cwd,
            config: options.config.as_deref(),
            vcs: self.vcs.map(Into::into),
            selection,
        })
    }

    fn change_scope(&self, changelist: Option<String>) -> Option<ChangeScope> {
        if let Some(cl) = changelist {
            Some(ChangeScope::PendingChangelist(cl))
        } else if self.changed {
            Some(ChangeScope::WorkingTree)
        } else if self.staged {
            Some(ChangeScope::Staged)
        } else {
            self.since.clone().map(ChangeScope::SinceRef)
        }
    }
}
