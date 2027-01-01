//! Evidence of stale reuse, not a prediction from source spelling.
use lintpile_core::{Confidence, Diagnostic, FileContext, Hint, Location, RuleCategory, Severity};
use serde::Deserialize;

pub(super) const STALE: &str = "arch/stale-build-reuse";
pub(super) const INVALID: &str = "arch/invalid-build-trial";

pub(super) fn applies(path: &camino::Utf8Path) -> bool {
    path.as_str().ends_with(".lintpile-build-trial.json")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trial {
    version: u32,
    complete: bool,
    factor: Factor,
    decision: Decision,
    seed: Observation,
    warm: Observation,
    clean: Observation,
    repeat: Observation,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Factor {
    Source,
    Profile,
    Tool,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Decision {
    Hit {
        seed_key: String,
        warm_key: String,
    },
    Skipped {},
    Executed {},
    Retained {
        invocation: String,
        owner: Owner,
        guard: Guard,
        delivery: Delivery,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Owner {
    Generator,
    Artist,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Guard {
    Exists,
    SourceKey,
    ByteMatch,
    ValidatedDigest,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Delivery {
    Unused {},
    Blocked {
        expected: String,
    },
    Consumed {
        output: String,
        verification: Verification,
    },
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Verification {
    None {},
    Destination { expected: String },
    Independent { expected: String, enforced: bool },
}

impl Delivery {
    fn validate(&self, retained: &str, current: &str) -> Result<(), &'static str> {
        match self {
            Self::Unused {} => (),
            Self::Blocked { expected } => {
                if expected != current || expected == retained {
                    return Err("blocked delivery requires an independent current mismatch");
                }
            }
            Self::Consumed {
                output,
                verification,
            } => {
                if output != retained {
                    return Err("consumer did not receive the retained output");
                }
                match verification {
                    Verification::None {} => (),
                    Verification::Destination { expected } => {
                        if expected != retained {
                            return Err("destination measurement disagrees with retained bytes");
                        }
                    }
                    Verification::Independent { expected, enforced } => {
                        if expected != current || (*enforced && expected != output) {
                            return Err(
                                "independent check conflicts with clean output or delivery",
                            );
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    context: String,
    input: String,
    producer: String,
    output: String,
}

// rule-source: arch/invalid-build-trial validate
impl Trial {
    fn validate(&self) -> Result<(), &'static str> {
        let Self {
            version,
            complete,
            seed,
            warm,
            clean,
            repeat,
            ..
        } = self;
        if *version != 1 || !complete {
            return Err("require a complete version 1 trial");
        }
        for row in [seed, warm, clean, repeat] {
            if [&row.context, &row.input, &row.producer, &row.output]
                .iter()
                .any(|s| s.trim().is_empty())
            {
                return Err("missing evidence identity");
            }
            if row.context != seed.context {
                return Err("other action inputs changed");
            }
        }
        if seed.input == warm.input || warm.input != clean.input || warm.input != repeat.input {
            return Err("isolate one change and repeat it in both clean builds");
        }
        if clean.output != repeat.output {
            return Err("clean builds disagree");
        }
        self.validate_decision()
    }

    fn validate_decision(&self) -> Result<(), &'static str> {
        let Self {
            seed,
            warm,
            clean,
            repeat,
            decision,
            ..
        } = self;
        let mut runs =
            std::collections::BTreeSet::from([&seed.producer, &clean.producer, &repeat.producer]);
        if runs.len() != 3 {
            return Err("seed and clean builds require independent executions");
        }
        if !matches!(decision, Decision::Executed {})
            && (warm.producer != seed.producer || warm.output != seed.output)
        {
            return Err("reuse does not match the seed producer and bytes");
        }
        match decision {
            Decision::Executed {} => {
                if !runs.insert(&warm.producer) || warm.output != clean.output {
                    return Err("warm execution is not independent or disagrees with clean builds");
                }
            }
            Decision::Skipped {} => (),
            Decision::Hit { seed_key, warm_key } => {
                if seed_key.trim().is_empty() || seed_key != warm_key {
                    return Err("cache hit requires matching nonempty keys");
                }
            }
            Decision::Retained {
                invocation,
                guard,
                delivery,
                ..
            } => {
                // The invocation ran but was not the writer of the retained file.
                if invocation.trim().is_empty() || !runs.insert(invocation) {
                    return Err("retention needs a separate warm invocation");
                }
                match guard {
                    Guard::Exists => (),
                    Guard::SourceKey => {
                        if matches!(self.factor, Factor::Source) {
                            return Err("the complete source key changed");
                        }
                    }
                    Guard::ByteMatch | Guard::ValidatedDigest => {
                        if warm.output != clean.output {
                            return Err("validated reuse disagrees with clean bytes");
                        }
                    }
                }
                delivery.validate(&warm.output, &clean.output)?;
            }
        }
        Ok(())
    }

    fn stale(&self) -> Option<(String, &'static str)> {
        if self.warm.output == self.clean.output {
            return None;
        }
        let (change, hint) = match self.factor {
            Factor::Source => (
                "source change",
                "Track the selected source content and repeat the trial.",
            ),
            Factor::Profile => (
                "profile change",
                "Include the effective profile in action inputs and repeat the trial.",
            ),
            Factor::Tool => (
                "tool change",
                "Track the resolved executable, not just its path or version, and repeat the trial.",
            ),
        };
        let source = match &self.decision {
            Decision::Hit { .. } => "Cache hit",
            Decision::Skipped {} => "Skipped action",
            Decision::Retained {
                owner: Owner::Generator,
                guard,
                delivery: Delivery::Consumed { verification, .. },
                ..
            } => {
                let source = match guard {
                    Guard::Exists => "The generator ran, but its existence guard",
                    Guard::SourceKey => "The generator ran, but its source-only key",
                    Guard::ByteMatch | Guard::ValidatedDigest => return None,
                };
                let hint = match verification {
                    Verification::None {} => {
                        "Regenerate or check the asset against current inputs and settings before use."
                    }
                    Verification::Destination { .. } => {
                        "Measuring the destination itself cannot prove freshness. Check an independent current reference before use."
                    }
                    Verification::Independent { .. } => {
                        "Block consumption when the independent check fails, or regenerate the asset."
                    }
                };
                return Some((
                    format!("{source} kept the old output after a {change}. The consumer received the old bytes. Two clean builds agree on different bytes."),
                    hint,
                ));
            }
            Decision::Executed {} | Decision::Retained { .. } => return None,
        };
        Some((
            format!("{source} kept the old output after a {change}. Two clean builds agree on different bytes."),
            hint,
        ))
    }
}

// rule-source: arch/stale-build-reuse validate
pub(super) fn check(ctx: &FileContext, text: &str) -> Option<Diagnostic> {
    let trial = serde_json::from_str::<Trial>(text)
        .map_err(|_| "expected the build trial JSON contract")
        .and_then(|trial| trial.validate().map(|()| trial));
    let (id, message, hint) = match trial {
        Err(reason) => (
            INVALID,
            format!("Cannot assess build reuse: {reason}."),
            "Regenerate the four observations for one action. See docs/build-cache-trials.md.",
        ),
        Ok(trial) => {
            let (message, hint) = trial.stale()?;
            (STALE, message, hint)
        }
    };
    Some(
        Diagnostic::new(
            id,
            super::LINTER_NAME,
            Severity::Error,
            message,
            Location::file(ctx.rel_path.clone()),
        )
        .with_category(RuleCategory::Architecture)
        .with_confidence(Confidence::High)
        .with_hint(Hint::new(hint)),
    )
}

#[cfg(test)]
mod tests;
