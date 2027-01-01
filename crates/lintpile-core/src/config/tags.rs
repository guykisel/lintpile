//! Tag defaults are not explicit ID opt-ins. In particular, never populate
//! `rules` from tags: some checks require an affirmative per-ID decision.
use std::{borrow::Cow, collections::BTreeMap};

use anyhow::{ensure, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{LintpileConfig, RuleSeverityOverride};
use crate::RuleMetadata;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct RuleTags {
    pub overrides: BTreeMap<String, RuleSeverityOverride>,
    #[serde(skip)]
    pub(super) resolved: BTreeMap<String, RuleSeverityOverride>,
}

impl RuleTags {
    pub fn is_empty(&self) -> bool {
        self.overrides.is_empty() && self.resolved.is_empty()
    }
}

impl LintpileConfig {
    /// Resolve against the winning definitions, not the ID prefix, source
    /// directory, matcher or enabled targets. An exact override breaks ties.
    pub fn tag_default(&self, rule: &RuleMetadata) -> Result<Option<RuleSeverityOverride>> {
        if self.rules.contains_key(&rule.id) {
            return Ok(None);
        }
        let mut matches = rule
            .tags
            .iter()
            .filter_map(|tag| self.rule_tags.overrides.get(tag).map(|value| (tag, *value)));
        let Some((first, value)) = matches.next() else {
            return Ok(None);
        };
        for (tag, other) in matches {
            ensure!(
                value == other,
                "conflicting [rule_tags] {first:?} and {tag:?} for {}; set its severity in [rules]",
                rule.id
            );
        }
        Ok(Some(value))
    }

    /// Bind a scan-local policy. Never reuse a previous catalog's expansion.
    pub fn for_rules<'a>(
        &self,
        rules: impl IntoIterator<Item = &'a RuleMetadata>,
    ) -> Result<Cow<'_, Self>> {
        if self.rule_tags.is_empty() {
            return Ok(Cow::Borrowed(self));
        }
        let mut config = self.clone();
        config.rule_tags.resolved.clear();
        for rule in rules {
            if let Some(value) = self.tag_default(rule)? {
                config.rule_tags.resolved.insert(rule.id.clone(), value);
            }
        }
        Ok(Cow::Owned(config))
    }
}
