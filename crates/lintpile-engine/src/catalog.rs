use super::{Engine, Linter, RuleMetadata};
use std::borrow::Cow;

impl Engine {
    pub fn new(linters: Vec<Box<dyn Linter>>) -> Self {
        Self {
            watch: None,
            linters,
            registered: None,
        }
    }

    /// Reuse the ordered metadata for reports and baseline provenance. Direct
    /// engine clients can still run ad hoc packs without building a catalog.
    pub fn registered(packs: lintpile_core::rule::RegisteredPacks) -> Self {
        let (linters, catalog) = packs.into_parts();
        let registered = Some(catalog.into_values().map(|r| r.metadata).collect());
        Self {
            watch: None,
            linters,
            registered,
        }
    }

    pub fn linters(&self) -> &[Box<dyn Linter>] {
        &self.linters
    }

    pub fn all_rules(&self) -> Vec<RuleMetadata> {
        self.rule_metadata().into_owned()
    }

    pub fn rule_metadata(&self) -> Cow<'_, [RuleMetadata]> {
        if let Some(rules) = &self.registered {
            return Cow::Borrowed(rules);
        }
        let mut rules = Vec::new();
        for linter in &self.linters {
            rules.extend(linter.rules());
        }
        rules.sort_by(|a, b| a.id.cmp(&b.id));
        Cow::Owned(rules)
    }
}
