use std::process::ExitCode;

use anyhow::{ensure, Result};
use camino::Utf8PathBuf;
use clap::Args;
use lintpile_core::Baseline;
use serde_json::json;

use super::baseline::{Changes, Comparison, Counts};
use super::SimpleFormat;

#[derive(Debug, Args)]
pub(super) struct DiffArgs {
    /// Approved snapshot.
    previous: Utf8PathBuf,
    /// Fresh unfiltered snapshot from check --write-baseline.
    current: Utf8PathBuf,
    /// Confirm external coverage and verify matching full-scan provenance in both snapshots.
    #[arg(long)]
    complete: bool,
    /// Create a new snapshot retaining only previously approved occurrences still observed.
    #[arg(long, requires = "complete")]
    pub(super) write_ratchet: Option<Utf8PathBuf>,
    #[arg(long, default_value = "human")]
    format: SimpleFormat,
}

fn total(counts: &Counts) -> u128 {
    counts.values().map(|&n| n as u128).sum()
}

pub(super) fn run(args: DiffArgs) -> Result<ExitCode> {
    let previous = Baseline::load(&args.previous)?;
    let current = Baseline::load(&args.current)?;
    let comparison = Comparison::new(&previous, &current, args.complete)?;
    let (changes, label) = match &comparison {
        Comparison::Preview(changes) => {
            ensure!(
                args.write_ratchet.is_none(),
                "--write-ratchet requires --complete"
            );
            (changes, "unseen")
        }
        Comparison::Verified(reduction) => {
            if let Some(path) = args.write_ratchet {
                reduction.save_new(&path)?;
            }
            (reduction.changes(), "resolved")
        }
    };
    let Changes {
        introduced,
        persistent,
        missing,
    } = changes;
    match args.format {
        SimpleFormat::Human => {
            println!(
                "{} introduced, {} persistent, {} {label}",
                total(introduced),
                total(persistent),
                total(missing)
            );
            for (key, count) in introduced {
                println!("+ {key} x{count}");
            }
            for (key, count) in missing {
                println!("{label} {key} x{count}");
            }
        }
        SimpleFormat::Json => println!(
            "{}",
            json!({
                "complete": matches!(comparison, Comparison::Verified(_)),
                "introduced": introduced,
                "persistent": persistent,
                (label): missing,
            })
        ),
    }
    Ok(ExitCode::from(u8::from(!introduced.is_empty())))
}
