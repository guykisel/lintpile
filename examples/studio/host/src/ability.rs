//! Check one resolved mode, not the Cartesian product of its flags.
use std::collections::BTreeMap;

use anyhow::{ensure, Context, Result};
use lintpile_core::{
    coverage::Coverage::{Covered, Missing, Unknown},
    records::inspect,
    Confidence, Diagnostic, FileContext, Inventory, LineIndex, Location, RuleCategory, Severity,
    Span,
};
use serde::Deserialize;
use toml::Spanned;

pub const INVALID: &str = "ember/invalid-ability";
pub const IMPOSSIBLE: &str = "ember/impossible-activation";

type Flags = BTreeMap<String, bool>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mode {
    revision: u32,
    complete: bool,
    parents: BTreeMap<String, Spanned<Flags>>,
    states: Spanned<Vec<Flags>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ability {
    mode: String,
    revision: u32,
    parent: String,
    policy: Policy,
    any: Spanned<Vec<Flags>>,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Policy {
    Extend,
    Replace,
}

#[derive(PartialEq)]
enum Blocker {
    Parent,
    Variant,
}

pub struct Catalog {
    modes: BTreeMap<String, Mode>,
    lines: LineIndex,
    text: String,
}

impl Catalog {
    pub fn new(modes: BTreeMap<String, Mode>, text: &str) -> Result<Self> {
        ensure!(
            modes.is_empty() || !text.starts_with('\u{feff}'),
            "use UTF-8 without BOM for ability modes"
        );
        Ok(Self {
            modes,
            lines: LineIndex::new(text),
            text: text.into(),
        })
    }

    fn location<T>(&self, item: &Spanned<T>) -> Location {
        let range = item.span();
        Location::file("ember.toml").with_span(
            Span::new(range.start, range.end),
            Some(self.lines.line_col(&self.text, range.start)),
        )
    }

    pub fn check(&self, ctx: &FileContext, text: &str) -> Vec<Diagnostic> {
        match self.analyze(ctx, text) {
            Ok(report) => report.into_iter().collect(),
            Err(reason) => vec![Diagnostic::new(
                INVALID,
                "ember",
                Severity::Error,
                format!("Ability not analyzed: {reason}"),
                Location::file(ctx.rel_path.clone()),
            )
            .with_category(RuleCategory::Correctness)
            .with_confidence(Confidence::High)],
        }
    }

    fn analyze(&self, ctx: &FileContext, text: &str) -> Result<Option<Diagnostic>> {
        ensure!(
            text.len() <= 65_536 && !text.starts_with('\u{feff}'),
            "use at most 64 KiB of UTF-8 without BOM"
        );
        let ability: Ability = toml::from_str(text).context("expected Ember ability TOML")?;
        let name =
            |s: &str| !s.trim().is_empty() && s.len() <= 64 && !s.chars().any(char::is_control);
        ensure!(
            name(&ability.mode) && name(&ability.parent),
            "invalid mode or parent name"
        );
        let mode = self.modes.get(&ability.mode).context("unknown mode")?;
        ensure!(
            mode.complete && mode.revision == ability.revision,
            "incomplete or mismatched mode revision"
        );
        let parent = mode
            .parents
            .get(&ability.parent)
            .context("unknown parent in this mode")?;
        let rows = mode.states.get_ref();
        let alternatives = ability.any.get_ref();
        ensure!(
            (1..=256).contains(&rows.len()) && (1..=16).contains(&alternatives.len()),
            "expected 1–256 states and 1–16 alternatives"
        );
        let schema = &rows[0];
        ensure!(
            schema.len() <= 32
                && schema.keys().all(|k| name(k))
                && rows.iter().all(|row| row.keys().eq(schema.keys())),
            "expected uniform states with at most 32 named flags"
        );
        ensure!(
            alternatives
                .iter()
                .chain([parent.get_ref()])
                .all(|guard| guard.keys().all(|key| schema.contains_key(key))),
            "undeclared flag"
        );

        self.evaluate(ctx, &ability, parent, &mode.states)
    }

    fn evaluate(
        &self,
        ctx: &FileContext,
        ability: &Ability,
        parent: &Spanned<Flags>,
        states: &Spanned<Vec<Flags>>,
    ) -> Result<Option<Diagnostic>> {
        let rows = states.get_ref();
        let alternatives = ability.any.get_ref();
        let cases = inspect(
            &(),
            Inventory::Complete,
            rows.iter().enumerate().map(|(i, row)| ((), i, row)),
            |row| {
                let allows = |guard: &Flags| guard.iter().all(|(key, value)| row[key] == *value);
                if ability.policy == Policy::Extend && !allows(parent.get_ref()) {
                    Missing(Blocker::Parent)
                } else if !alternatives.iter().any(allows) {
                    Missing(Blocker::Variant)
                } else {
                    Covered(())
                }
            },
        );
        match cases.active() {
            Covered(_) => return Ok(None),
            Unknown => anyhow::bail!("incomplete mode evidence"),
            Missing(()) => {}
        }
        let blocked = cases
            .contrary()
            .iter()
            .filter(|row| row.evidence == Blocker::Parent)
            .count();
        let range = ability.any.span();
        let total = rows.len();
        let remaining = total - blocked;
        let reason = if blocked == 0 {
            format!("no alternative matches any of the {remaining} legal states")
        } else if remaining == 0 {
            format!("the parent excludes all {blocked} legal states")
        } else {
            format!(
                "parent excludes {blocked} of {total} states; no alternative matches the remaining {remaining}"
            )
        };
        let mut report = Diagnostic::new(
            IMPOSSIBLE,
            "ember",
            Severity::Warning,
            format!("Cannot activate in mode {}: {reason}.", ability.mode),
            ctx.location(Span::new(range.start, range.end)),
        )
        .with_category(RuleCategory::Correctness)
        .with_confidence(Confidence::High);
        if blocked > 0 {
            report = report.with_related(self.location(parent), "inherited requirements");
        }
        Ok(Some(
            report.with_related(self.location(states), "legal mode states"),
        ))
    }
}
