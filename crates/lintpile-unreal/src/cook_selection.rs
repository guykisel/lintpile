//! Compare resolved cook evidence, not the possible closure of asset imports.
use std::collections::{BTreeMap, BTreeSet};

use lintpile_core::{
    graph::{ConditionalGraph, Edge, Guard},
    Confidence, Diagnostic, FileContext, Inventory, Location, RuleCategory, Severity,
};
use serde::Deserialize;

pub(super) const INVALID: &str = "unreal/cook-selection-invalid";
pub(super) const EXTRA: &str = "unreal/cook-selection-expansion";
const FORMAT_VERSION: u32 = 1;
const MAX_STEPS: usize = 12;

pub(super) mod preview;

/// Independently expected identity of one cook.
#[derive(Clone, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub engine: String,
    pub revision: String,
    pub target: String,
    pub invocation: String,
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct Root {
    package: String,
    source: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    roots: Vec<Root>,
    selected: Vec<String>,
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct Instigator {
    from: String,
    to: String,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Report {
    version: u32,
    planned: Scope,
    observed: Scope,
    config: String,
    mounts: Vec<String>,
    config_complete: bool,
    mounts_complete: bool,
    selection_complete: bool,
    allowed: Selection,
    actual: Selection,
    instigators: Vec<Instigator>,
}

fn label(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.trim() == s && !s.chars().any(char::is_control)
}

pub(crate) fn package(s: &str) -> bool {
    label(s) && super::cook_list::package(s)
}

struct Index<'a> {
    roots: BTreeSet<&'a Root>,
    selected: BTreeSet<&'a str>,
}

impl Selection {
    fn index(&self, valid: fn(&str) -> bool) -> Result<Index<'_>, &'static str> {
        let roots: BTreeSet<_> = self.roots.iter().collect();
        let selected: BTreeSet<_> = self.selected.iter().map(String::as_str).collect();
        if roots.len() != self.roots.len()
            || selected.len() != self.selected.len()
            || roots
                .iter()
                .any(|r| !valid(&r.package) || !label(&r.source))
            || selected.iter().any(|p| !valid(p))
        {
            return Err("Expected unique package/source requests and unique long package names");
        }
        Ok(Index { roots, selected })
    }
}

// rule-source: unreal/cook-selection-invalid validate
fn validate(report: &Report, actual: &Index<'_>) -> Result<(), &'static str> {
    let scope = &report.planned;
    if report.version != FORMAT_VERSION
        || report.observed != *scope
        || [
            &scope.engine,
            &scope.revision,
            &scope.target,
            &scope.invocation,
            &report.config,
        ]
        .iter()
        .any(|s| !label(s))
    {
        return Err("Expected version 1, matching planned and observed cook scope and a config ID");
    }
    if !report.config_complete || !report.mounts_complete || !report.selection_complete {
        return Err("Incomplete config, mounts or selection; cook expansion is unknown");
    }
    let mounts: BTreeSet<_> = report
        .mounts
        .iter()
        .filter(|m| label(m))
        .filter_map(|m| m.strip_prefix('/'))
        .collect();
    if mounts.is_empty()
        || mounts.len() != report.mounts.len()
        || mounts.iter().any(|m| !super::cook_list::component(m))
    {
        return Err("Expected unique mount names like /Game");
    }
    for path in actual
        .selected
        .iter()
        .copied()
        .chain(actual.roots.iter().map(|r| r.package.as_str()))
    {
        let (mount, _) = path[1..].split_once('/').ok_or("Missing package mount")?;
        if !mounts.contains(mount) {
            return Err("Observed package outside the reported mounts");
        }
    }
    Ok(())
}

fn validate_edges(edges: &[Instigator], actual: &Index<'_>) -> Result<(), &'static str> {
    let mut seen = BTreeSet::new();
    for edge in edges {
        if !seen.insert(edge)
            || !label(&edge.reason)
            || !actual.selected.contains(edge.from.as_str())
            || !actual.selected.contains(edge.to.as_str())
        {
            return Err("Expected unique instigator edges between selected packages with a reason");
        }
    }
    Ok(())
}

/// Never use allowances, instigators or requested roots as selected packages.
pub(crate) fn selected_game(
    scope: &Scope,
    ctx: &FileContext,
) -> Result<(String, BTreeSet<String>), String> {
    let report: Report = serde_json::from_slice(&ctx.bytes).map_err(|e| e.to_string())?;
    let actual = report.actual.index(package)?;
    validate(&report, &actual)?;
    report.allowed.index(package)?;
    instigator_tree(ctx, &actual, &report.instigators)?;
    if &report.observed != scope
        || !report.mounts.iter().any(|m| m == "/Game")
        || report
            .mounts
            .iter()
            .any(|m| m != "/Game" && m.eq_ignore_ascii_case("/Game"))
    {
        return Err("expected matching cook scope and /Game mount".into());
    }
    Ok((
        report.config,
        report
            .actual
            .selected
            .into_iter()
            .filter(|p| p.starts_with("/Game/"))
            .collect(),
    ))
}

// Walk the shared search tree, bounding output even for a long chain of additions.
fn route<'a>(mut path: &'a str, parents: &Parents<'a>) -> String {
    let mut steps = Vec::new();
    for _ in 0..MAX_STEPS {
        let (from, reason) = parents[path];
        steps.push(format!("{reason} → {path}"));
        if from.is_empty() {
            steps.reverse();
            return steps.join(" → ");
        }
        path = from;
    }
    steps.reverse();
    format!("… → {path} → {}", steps.join(" → "))
}

// rule-source: unreal/cook-selection-expansion walk
fn compare(ctx: &FileContext, report: &Report) -> Result<Vec<String>, &'static str> {
    let actual = report.actual.index(package)?;
    validate(report, &actual)?;
    differences(
        ctx,
        &report.allowed.index(package)?,
        &actual,
        &report.instigators,
    )
}

fn differences(
    ctx: &FileContext,
    allowed: &Index<'_>,
    actual: &Index<'_>,
    edges: &[Instigator],
) -> Result<Vec<String>, &'static str> {
    let parents = instigator_tree(ctx, actual, edges)?;
    let mut findings = Vec::new();
    for root in actual.roots.difference(&allowed.roots) {
        findings.push(format!(
            "Unexpected cook root {} from {}",
            root.package, root.source
        ));
    }
    for path in actual.selected.difference(&allowed.selected) {
        findings.push(format!(
            "Selected package {path} exceeds cook budget: {}",
            route(path, &parents)
        ));
    }
    Ok(findings)
}

type Parents<'a> = BTreeMap<&'a str, (&'a str, &'a str)>;

fn instigator_tree<'a>(
    ctx: &FileContext,
    actual: &Index<'a>,
    edges: &'a [Instigator],
) -> Result<Parents<'a>, &'static str> {
    validate_edges(edges, actual)?;
    // The empty synthetic source cannot collide with a long package name.
    let roots = actual
        .roots
        .iter()
        .filter(|r| actual.selected.contains(r.package.as_str()))
        .map(|r| ("", r.package.as_str(), r.source.as_str()));
    let links = edges
        .iter()
        .map(|e| (e.from.as_str(), e.to.as_str(), e.reason.as_str()));
    let graph = ConditionalGraph::new(
        Inventory::Complete,
        roots.chain(links).map(|(from, to, kind)| Edge {
            from,
            to,
            kind,
            guard: Guard::Always,
            site: Location::file(ctx.rel_path.clone()),
        }),
    );
    let paths = graph.paths_from(&"", &(), |_| true);
    let parents: BTreeMap<_, _> = paths
        .tree_edges()
        .map(|e| (e.to, (e.from, e.kind)))
        .collect();
    if parents.len() != actual.selected.len() {
        return Err("Selected package without an instigator path from a selected root");
    }
    Ok(parents)
}

pub(super) fn check(ctx: &FileContext, text: &str) -> Vec<Diagnostic> {
    let result = serde_json::from_str(text)
        .map_err(|err| err.to_string())
        .and_then(|report| compare(ctx, &report).map_err(str::to_owned));
    diagnostics(ctx, result, "")
}

fn diagnostics(
    ctx: &FileContext,
    result: Result<Vec<String>, String>,
    prefix: &str,
) -> Vec<Diagnostic> {
    let error = |rule, message| {
        Diagnostic::new(
            rule,
            super::LINTER_NAME,
            Severity::Error,
            format!("{prefix}{message}"),
            Location::file(ctx.rel_path.clone()),
        )
        .with_category(RuleCategory::Correctness)
        .with_confidence(Confidence::High)
    };
    match result {
        Err(reason) => vec![error(INVALID, reason)],
        Ok(messages) => messages.into_iter().map(|m| error(EXTRA, m)).collect(),
    }
}

#[cfg(test)]
mod tests;
