//! One declaration supplies both catalog metadata and the identity of each hit.
//! The callback type belongs to the pass, not to the pack interface.
use lintpile_core::{
    Diagnostic, FileContext, Location, RuleCategory, RuleMetadata, Severity, Span,
};

use crate::{rule_meta, DEFAULT_CONFIDENCE, LINTER_NAME};

pub(super) struct Rule<C> {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub severity: Severity,
    pub category: RuleCategory,
    pub fixable: bool,
    pub tags: &'static [&'static str],
    pub check: C,
}

impl<C> Rule<C> {
    pub(super) fn metadata(&self) -> RuleMetadata {
        rule_meta(
            self.id,
            self.name,
            self.description,
            self.severity,
            self.category,
            self.fixable,
            self.tags,
        )
    }

    pub(super) fn report<'a>(&self, ctx: &'a FileContext) -> Report<'a> {
        Report {
            id: self.id,
            category: self.category,
            severity: self.severity,
            ctx,
        }
    }
}

/// Bind source coordinates without giving metadata checks access to content.
pub(super) struct Report<'a> {
    id: &'static str,
    category: RuleCategory,
    severity: Severity,
    ctx: &'a FileContext,
}

impl Report<'_> {
    pub(super) fn file(self, message: impl Into<String>) -> Diagnostic {
        let location = Location::file(self.ctx.rel_path.clone());
        self.finding(message, location)
    }

    pub(super) fn at(&self, span: Span, message: impl Into<String>) -> Diagnostic {
        let location = self.ctx.location(span);
        self.finding(message, location)
    }

    fn finding(&self, message: impl Into<String>, location: Location) -> Diagnostic {
        Diagnostic::new(self.id, LINTER_NAME, self.severity, message, location)
            .with_category(self.category)
            .with_confidence(DEFAULT_CONFIDENCE)
    }
}
