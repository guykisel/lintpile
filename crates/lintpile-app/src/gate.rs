//! Evaluate check policy once for exit status, telemetry and human explanations.
use std::collections::BTreeMap;
use std::io::{self, Write};

use clap::{Args, ValueEnum};
use lintpile_core::{Confidence, Diagnostic, PolicyConfig, RuleCategory, Severity};
use lintpile_telemetry::Enforcement;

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

    /// Block if selected source exceeds the read limit, is binary or is not valid UTF-8.
    #[arg(long)]
    require_source: bool,

    /// Shadow rollout mode: report findings & telemetry but always exit 0.
    #[arg(long)]
    shadow: bool,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Advisory {
    Shadow,
    Category(RuleCategory),
    Confidence(Confidence),
}

impl Advisory {
    // Attribute each excluded finding once. Shadow overrides all other gates.
    fn reason(d: &Diagnostic, policy: &PolicyConfig, shadow: bool) -> Option<Self> {
        if shadow {
            Some(Self::Shadow)
        } else if !policy.fail_on_categories.is_empty()
            && !policy.fail_on_categories.contains(&d.category)
        {
            Some(Self::Category(d.category))
        } else if d.confidence < policy.min_fail_confidence {
            Some(Self::Confidence(policy.min_fail_confidence))
        } else {
            None
        }
    }
}

impl GateArgs {
    pub(super) fn evaluate(
        &self,
        policy: &PolicyConfig,
        diagnostics: &[Diagnostic],
        incomplete: bool,
    ) -> Decision {
        let threshold = match self.fail_on {
            Some(FailLevel::Error) => Severity::Error,
            Some(FailLevel::Warning) => Severity::Warning,
            None => policy.fail_on_severity,
        };
        let shadow = self.shadow || policy.shadow;
        let mut blocked = self.require_source && incomplete;
        let mut advisory = BTreeMap::new();
        for d in diagnostics {
            if d.severity < threshold {
                continue;
            }
            match Advisory::reason(d, policy, shadow) {
                None => blocked = true,
                Some(reason) if d.severity == Severity::Error => {
                    *advisory.entry(reason).or_default() += 1;
                }
                Some(_) => {}
            }
        }
        let enforcement = if shadow {
            Enforcement::Shadow
        } else if blocked {
            Enforcement::Block
        } else {
            Enforcement::Pass
        };
        Decision {
            enforcement,
            advisory,
        }
    }
}

pub(super) struct Decision {
    pub(super) enforcement: Enforcement,
    advisory: BTreeMap<Advisory, usize>,
}

impl Decision {
    pub(super) fn write_advisories(&self, writer: &mut impl Write) -> io::Result<()> {
        if self.advisory.is_empty() {
            return Ok(());
        }
        let reasons: Vec<_> = self
            .advisory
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
}
