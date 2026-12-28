//! CLI policy switches and human explanations.
use clap::{Args, ValueEnum};
use lintpile_core::Severity;
use lintpile_runner::{Advisories, Advisory, Gate};
use std::io::{self, Write};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum FailLevel {
    Error,
    Warning,
}

#[derive(Debug, Args)]
pub(super) struct GateArgs {
    /// Override only the failure severity threshold. Category, confidence and shadow policy still apply.
    #[arg(long)]
    fail_on: Option<FailLevel>,

    /// Block for missing required bytes, unusable source text or incomplete workspace inventories.
    #[arg(long)]
    require_source: bool,

    /// Shadow rollout mode: report findings & telemetry but always exit 0.
    #[arg(long)]
    shadow: bool,
}

impl From<GateArgs> for Gate {
    fn from(args: GateArgs) -> Self {
        Self {
            fail_on: args.fail_on.map(|level| match level {
                FailLevel::Error => Severity::Error,
                FailLevel::Warning => Severity::Warning,
            }),
            shadow: args.shadow,
            require_source: args.require_source,
        }
    }
}

pub(super) fn write_advisories(advisory: &Advisories, writer: &mut impl Write) -> io::Result<()> {
    if advisory.is_empty() {
        return Ok(());
    }
    let reasons: Vec<_> = advisory
        .iter()
        .map(|(reason, count)| match reason {
            Advisory::Shadow => format!("{count} (shadow mode)"),
            Advisory::Category(category) => {
                format!("{count} (category '{}' excluded)", category.as_str())
            }
            Advisory::Confidence(min) => format!("{count} (confidence below {})", min.as_str()),
        })
        .collect();
    writeln!(writer, "Advisory errors: {}.", reasons.join(", "))
}
