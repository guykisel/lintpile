//! Closed Ember conversations. Persistent facts say a *whole* visit is
//! reachable. Flags from different visits are never merged.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};
use lintpile_core::{
    coverage::Coverage::{Covered, Missing},
    grounded::{derive, Clause},
    records::inspect,
    Confidence, Diagnostic, FileContext, Inventory, Location, RuleCategory, Severity, Span,
};
use serde::Deserialize;
use toml::Spanned;

pub const INVALID: &str = "ember/invalid-dialogue";
pub const UNREACHABLE: &str = "ember/unreachable-choice";

type Flags = BTreeMap<String, bool>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Story {
    complete: bool,
    entry: Spanned<String>,
    initial: Flags,
    nodes: BTreeMap<String, Node>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    mode: Mode,
    choices: Vec<Spanned<Choice>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Menu,
    First,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    to: String,
    feature: Option<String>,
    #[serde(default)]
    when: Flags,
    #[serde(default)]
    set: Flags,
}

impl Choice {
    fn enabled(&self, features: &Flags) -> bool {
        self.feature.as_ref().is_none_or(|f| features[f])
    }
}

fn name(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && !id.chars().any(char::is_control)
}

impl Story {
    fn validate(&self, features: &Flags) -> Result<()> {
        ensure!(
            self.complete,
            "need a closed conversation with all entry and state effects"
        );
        ensure!(
            self.initial.len() <= 6
                && self.nodes.len() <= 64
                && self.nodes.values().map(|n| n.choices.len()).sum::<usize>() <= 128,
            "limit: 6 flags, 64 nodes and 128 choices"
        );
        ensure!(
            self.nodes.contains_key(self.entry.get_ref()),
            "unknown entry"
        );
        ensure!(
            self.nodes
                .keys()
                .chain(self.initial.keys())
                .all(|s| name(s)),
            "invalid node or flag name"
        );
        for edge in self
            .nodes
            .values()
            .flat_map(|n| &n.choices)
            .map(Spanned::get_ref)
        {
            ensure!(self.nodes.contains_key(&edge.to), "unknown destination");
            ensure!(
                edge.when
                    .keys()
                    .chain(edge.set.keys())
                    .all(|k| self.initial.contains_key(k)),
                "undeclared flag"
            );
            if let Some(feature) = &edge.feature {
                ensure!(
                    name(feature) && features.contains_key(feature),
                    "unknown Ember feature"
                );
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Fact<'a> {
    Visit(&'a str, u8),
    Feature(&'a str),
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
enum Site<'a> {
    Entry,
    Feature(&'a str),
    Step(&'a str, usize, u8),
}

fn assign(bits: &BTreeMap<&str, u8>, mut state: u8, writes: &Flags) -> u8 {
    for (flag, &on) in writes {
        let bit = bits[flag.as_str()];
        if on {
            state |= bit;
        } else {
            state &= !bit;
        }
    }
    state
}

fn location<T>(ctx: &FileContext, item: &Spanned<T>) -> Location {
    let range = item.span();
    ctx.location(Span::new(range.start, range.end))
}

struct Plan<'a> {
    clauses: BTreeMap<Site<'a>, Clause<Fact<'a>>>,
    shadowed: BTreeMap<Site<'a>, usize>,
}

impl<'a> Plan<'a> {
    fn new(story: &'a Story, features: &Flags) -> Self {
        let bits: BTreeMap<_, _> = story
            .initial
            .keys()
            .enumerate()
            .map(|(i, k)| (k.as_str(), 1u8 << i))
            .collect();
        let entry = Fact::Visit(story.entry.get_ref(), assign(&bits, 0, &story.initial));
        let clauses = BTreeMap::from([(
            Site::Entry,
            Clause {
                requires: BTreeSet::new(),
                establishes: entry,
            },
        )]);
        let mut plan = Self {
            clauses,
            shadowed: BTreeMap::new(),
        };
        for (node, group) in &story.nodes {
            for state in 0..(1u8 << bits.len()) {
                plan.lower(node, group, state, &bits, features);
            }
        }
        plan
    }

    // Do not merge visits before applying guards, priority and assignments.
    fn lower(
        &mut self,
        node: &'a str,
        group: &'a Node,
        state: u8,
        bits: &BTreeMap<&str, u8>,
        features: &Flags,
    ) {
        let mut first = None;
        for (index, item) in group.choices.iter().enumerate() {
            let edge = item.get_ref();
            // Applying a conjunction as writes leaves a state unchanged exactly when it matches.
            if assign(bits, state, &edge.when) != state {
                continue;
            }
            let site = Site::Step(node, index, state);
            if let Some(earlier) = first {
                self.shadowed.insert(site, earlier);
                continue;
            }
            let mut requires = BTreeSet::from([Fact::Visit(node, state)]);
            if let Some(feature) = &edge.feature {
                requires.insert(Fact::Feature(feature));
                if features[feature] {
                    self.clauses
                        .entry(Site::Feature(feature))
                        .or_insert(Clause {
                            requires: BTreeSet::new(),
                            establishes: Fact::Feature(feature),
                        });
                }
            }
            self.clauses.insert(
                site,
                Clause {
                    requires,
                    establishes: Fact::Visit(&edge.to, assign(bits, state, &edge.set)),
                },
            );
            if matches!(group.mode, Mode::First) && edge.enabled(features) {
                first = Some(index);
            }
        }
    }
}

fn arrival(
    ctx: &FileContext,
    story: &Story,
    mut hit: Diagnostic,
    proof: Vec<&Site<'_>>,
) -> Diagnostic {
    let truncated = proof.len() > 16;
    for step in proof.into_iter().take(16) {
        match *step {
            Site::Entry => {
                hit = hit.with_related(location(ctx, &story.entry), "example arrival starts here")
            }
            Site::Step(from, i, _) => {
                hit = hit.with_related(
                    location(ctx, &story.nodes[from].choices[i]),
                    "example arrival via this choice",
                )
            }
            Site::Feature(feature) => {
                hit = hit.with_related(
                    Location::file("ember.toml"),
                    format!("enabled feature {feature}"),
                )
            }
        }
    }
    if truncated {
        hit = hit.with_related(
            location(ctx, &story.entry),
            "example path truncated after 16 steps",
        );
    }
    hit
}

fn analyze(ctx: &FileContext, story: &Story, features: &Flags) -> Vec<Diagnostic> {
    let plan = Plan::new(story, features);
    let paths = derive(&plan.clauses, Inventory::Complete);
    let mut reports = Vec::new();
    for (node, group) in &story.nodes {
        let visits: Vec<_> = paths
            .facts()
            .filter_map(|fact| match fact {
                Fact::Visit(at, s) if *at == node => Some(*s),
                _ => None,
            })
            .collect();
        let Some(&sample) = visits.first() else {
            continue;
        };
        for (index, item) in group.choices.iter().enumerate() {
            if !item.get_ref().enabled(features) {
                continue;
            }
            let cases = inspect(
                &(),
                paths.inventory(),
                visits.iter().map(|&s| ((), s, Site::Step(node, index, s))),
                |site| {
                    if plan.clauses.contains_key(&site) {
                        Covered(())
                    } else {
                        Missing(plan.shadowed.get(&site).copied())
                    }
                },
            );
            if !matches!(cases.active(), Missing(())) {
                continue;
            }
            let blockers: BTreeSet<usize> =
                cases.contrary().iter().filter_map(|w| w.evidence).collect();
            let reason = if blockers.is_empty() {
                "guard false on every arrival"
            } else {
                "earlier branches take every matching arrival"
            };
            let mut hit = Diagnostic::new(
                UNREACHABLE,
                "ember",
                Severity::Warning,
                format!(
                    "{node} choice {} to {}: {reason} ({} reachable states)",
                    index + 1,
                    item.get_ref().to,
                    visits.len()
                ),
                location(ctx, item),
            )
            .with_category(RuleCategory::Correctness)
            .with_confidence(Confidence::High);
            for previous in blockers {
                hit = hit.with_related(location(ctx, &group.choices[previous]), "selected first");
            }
            if let Covered(proof) = paths.proof(&Fact::Visit(node, sample)) {
                hit = arrival(ctx, story, hit, proof);
            }
            reports.push(hit);
        }
    }
    reports
}

pub fn check(ctx: &FileContext, text: &str, features: &Flags) -> Vec<Diagnostic> {
    let parse = || -> Result<Story> {
        ensure!(!text.starts_with('\u{feff}'), "use UTF-8 without BOM");
        ensure!(text.len() <= 65_536, "limit: 64 KiB");
        let story: Story =
            toml::from_str(text).map_err(|_| anyhow::anyhow!("expected Ember dialogue TOML"))?;
        story.validate(features)?;
        Ok(story)
    };
    match parse() {
        Ok(story) => analyze(ctx, &story, features),
        Err(reason) => vec![Diagnostic::new(
            INVALID,
            "ember",
            Severity::Error,
            format!("Dialogue not analyzed: {reason}"),
            Location::file(ctx.rel_path.clone()),
        )
        .with_category(RuleCategory::Correctness)
        .with_confidence(Confidence::High)],
    }
}
