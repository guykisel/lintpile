use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::process::ExitCode;

use anyhow::{Context, Result};
use camino::Utf8PathBuf;
use clap::Args;
use serde_json::json;
use vetkit_core::Baseline;

use super::SimpleFormat;

#[derive(Debug, Args)]
pub(super) struct DiffArgs {
    /// Approved snapshot.
    previous: Utf8PathBuf,
    /// Fresh unfiltered snapshot from check --write-baseline.
    current: Utf8PathBuf,
    /// Confirm both snapshots cover comparable full workspaces with the same policy.
    #[arg(long)]
    complete: bool,
    /// Create a new snapshot retaining only previously approved occurrences still observed.
    #[arg(long, requires = "complete")]
    write_ratchet: Option<Utf8PathBuf>,
    #[arg(long, default_value = "human")]
    format: SimpleFormat,
}

type Counts = BTreeMap<String, usize>;

fn excess(left: &Counts, right: &Counts) -> Counts {
    left.iter()
        .filter_map(|(key, count)| {
            let extra = count.saturating_sub(right.get(key).copied().unwrap_or(0));
            (extra > 0).then(|| (key.clone(), extra))
        })
        .collect()
}

fn total(counts: &Counts) -> u128 {
    counts.values().map(|&n| n as u128).sum()
}

pub(super) fn run(args: DiffArgs) -> Result<ExitCode> {
    let old = Baseline::load(&args.previous)?.fingerprints;
    let new = Baseline::load(&args.current)?.fingerprints;
    let introduced = excess(&new, &old);
    let missing = excess(&old, &new);
    let persistent = excess(&old, &missing);
    let label = if args.complete { "resolved" } else { "unseen" };
    if let Some(path) = args.write_ratchet {
        let mut bytes = serde_json::to_vec_pretty(&json!({
            "version": Baseline::CURRENT_VERSION,
            "fingerprints": persistent,
        }))?;
        bytes.push(b'\n');
        File::create_new(&path)
            .with_context(|| format!("cannot create new baseline at {path}"))?
            .write_all(&bytes)?;
    }
    match args.format {
        SimpleFormat::Human => {
            println!(
                "{} introduced, {} persistent, {} {label}",
                total(&introduced),
                total(&persistent),
                total(&missing)
            );
            for (key, count) in &introduced {
                println!("+ {key} x{count}");
            }
            for (key, count) in &missing {
                println!("{label} {key} x{count}");
            }
        }
        SimpleFormat::Json => println!(
            "{}",
            json!({
                "complete": args.complete,
                "introduced": introduced,
                "persistent": persistent,
                (label): missing,
            })
        ),
    }
    Ok(ExitCode::from(u8::from(!introduced.is_empty())))
}
