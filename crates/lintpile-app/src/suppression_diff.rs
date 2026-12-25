//! Compare one CI-selected pair without discovering policy in either checkout.
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::process::ExitCode;

use anyhow::{ensure, Context, Result};
use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{FileContext, Linter, LintpileConfig};

#[derive(Debug, clap::Args)]
pub(super) struct Args {
    /// Logical source path used for language selection and finding identity on both sides.
    #[arg(long)]
    path: Utf8PathBuf,
    /// Regular file containing the accepted bytes.
    previous: Utf8PathBuf,
    /// Regular file containing the proposed bytes.
    current: Utf8PathBuf,
}

pub(super) fn fixed_policy(options: &super::RuleOptions) -> Result<LintpileConfig> {
    ensure!(
        options.config.is_none()
            && options.rule_dir.is_empty()
            && options.rule.is_empty()
            && !options.no_builtin_rules
            && std::env::var_os("LINTPILE_RULE_DIRS").is_none(),
        "suppression-diff requires built-ins only; remove config and rule options"
    );
    let mut config = LintpileConfig::default();
    // Even the default configuration looks for a local rules directory.
    config.linters.yaml.rule_dirs.clear();
    Ok(config)
}

fn snapshot(input: &Utf8Path, path: &Utf8Path, limit: u64) -> Result<FileContext> {
    ensure!(
        input.symlink_metadata()?.is_file(),
        "expected a regular file"
    );
    let mut bytes = Vec::new();
    std::fs::File::open(input)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "snapshot exceeds text limit");
    Ok(FileContext::from_bytes(
        path.to_owned(),
        path.to_owned(),
        bytes,
    ))
}

type Grants = BTreeSet<String>;
type Lines<'a> = BTreeMap<Option<&'a str>, Vec<Grants>>;

struct Evidence<'a> {
    file: Grants,
    lines: Lines<'a>,
    hidden: BTreeMap<(Option<&'a str>, String), usize>,
}

fn evidence<'a>(
    ctx: &'a FileContext,
    config: &LintpileConfig,
    linters: &[Box<dyn Linter>],
) -> Result<Evidence<'a>> {
    let text = ctx.text().context("expected a UTF-8 text snapshot")?;
    let index = ctx.line_index.as_ref().context("missing line index")?;
    let anchor = |line| index.line_text(text, line);
    let grants = linters
        .iter()
        .find_map(|l| l.suppressions(ctx, config))
        .context("suppression-diff requires a supported comment parser on both sides")?;
    let file = grants.file_rules().map(str::to_owned).collect();
    let mut targets = BTreeMap::<usize, Grants>::new();
    for (line, rule) in grants.line_rules() {
        if !grants.is_suppressed(rule, None)
            && (rule == "*" || !grants.is_suppressed("*", Some(line)))
        {
            targets.entry(line).or_default().insert(rule.to_owned());
        }
    }
    // Match repeated identical lines in source order. One accepted wildcard must
    // not pay for grants on two different occurrences of the same source text.
    let mut lines = Lines::new();
    for (line, rules) in targets {
        lines.entry(anchor(line)).or_default().push(rules);
    }
    let mut hidden = BTreeMap::new();
    for diagnostic in linters.iter().flat_map(|l| l.check_file(ctx, config)) {
        let line = diagnostic.location.line_col.map(|pos| pos.line);
        if grants.is_suppressed(&diagnostic.rule_id, line) {
            *hidden
                .entry((line.and_then(anchor), diagnostic.fingerprint))
                .or_default() += 1;
        }
    }
    Ok(Evidence {
        file,
        lines,
        hidden,
    })
}

pub(super) fn run(
    args: &Args,
    config: &LintpileConfig,
    linters: &[Box<dyn Linter>],
) -> Result<ExitCode> {
    let read = |file: &Utf8Path| snapshot(file, &args.path, config.workspace.max_text_read_bytes);
    let previous = read(&args.previous)?;
    let current = read(&args.current)?;
    let old = evidence(&previous, config, linters)?;
    let new = evidence(&current, config, linters)?;
    let covered = |rule: &str| old.file.contains("*") || old.file.contains(rule);
    let files = new.file.iter().filter(|rule| !covered(rule)).count();
    let mut lines = 0;
    for (anchor, occurrences) in new.lines {
        let mut previous = old.lines.get(&anchor).into_iter().flatten();
        for rules in occurrences {
            let mut additions = rules.iter().filter(|rule| !covered(rule)).peekable();
            if additions.peek().is_none() {
                continue;
            }
            let accepted = previous.next();
            lines += additions
                .filter(|rule| {
                    !accepted.is_some_and(|set| set.contains("*") || set.contains(*rule))
                })
                .count();
        }
    }
    let hidden: usize = new
        .hidden
        .iter()
        .map(|(key, count)| count.saturating_sub(old.hidden.get(key).copied().unwrap_or_default()))
        .sum();
    println!(
        "{}",
        serde_json::json!({
            "new_file_grants": files,
            "new_line_grants": lines,
            "new_hidden_findings": hidden,
        })
    );
    Ok(ExitCode::from(u8::from(files + lines + hidden > 0)))
}
