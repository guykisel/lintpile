//! Evaluate project enforcement without rendering or flushing telemetry.
use lintpile_core::{Confidence, Diagnostic, PolicyConfig, RuleCategory, Severity};
use lintpile_telemetry::Enforcement;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default)]
pub struct Gate {
    pub fail_on: Option<Severity>,
    pub require_source: bool,
    pub shadow: bool,
}

pub type Advisories = BTreeMap<Advisory, usize>;

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Advisory {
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

impl Gate {
    pub(crate) fn evaluate(
        self,
        policy: &PolicyConfig,
        diagnostics: &[Diagnostic],
        incomplete: bool,
    ) -> (Enforcement, Advisories) {
        let threshold = self.fail_on.unwrap_or(policy.fail_on_severity);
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
        (enforcement, advisory)
    }
}
