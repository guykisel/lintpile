//! Trace one exact source spelling through editor hard-game edges. No claim
//! about code execution, actual cook instigators, saves or runtime availability.
use lintpile_core::{
    graph::{ConditionalGraph, Edge, Guard},
    FileContext, Inventory, Location,
};
use serde::Serialize;
use std::collections::BTreeMap;

pub use crate::cook_selection::Scope;
use crate::{cook_selection, uasset::registry};

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    Listed,
    NotListed,
    /// Editor identity outside the cook report vocabulary (for example, '+').
    Unrepresentable,
}

#[derive(Serialize)]
pub struct Package {
    /// One shortest confirmed editor hard-game path, back to the literal root.
    pub parent: Option<String>,
    pub selection: Selection,
    /// False for both a missing source row and an unavailable outgoing query.
    pub outgoing_known: bool,
}

#[derive(Serialize)]
pub struct Review {
    pub scope: Scope,
    pub registry: Location,
    pub cook: Location,
    pub config: String,
    pub root: String,
    pub sites: Vec<Location>,
    pub packages: BTreeMap<String, Package>,
}

// The existing warning needs only a prefix. This join needs an entire value.
// Refuse even a known prefix if a macro, escape or second argument follows.
fn literal<'a>(node: tree_sitter::Node<'_>, text: &'a str) -> Option<&'a str> {
    let mut value = super::strip_parentheses(node)?;
    if value.kind() == "call_expression" {
        let function = value.child_by_field_name("function")?;
        let args = value.child_by_field_name("arguments")?;
        if &text[function.byte_range()] != "TEXT" || super::argument(args, 1).is_some() {
            return None;
        }
        value = super::strip_parentheses(super::argument(args, 0)?)?;
    }
    let body = text[value.byte_range()]
        .strip_prefix('"')?
        .strip_suffix('"')?;
    if value.kind() != "string_literal" {
        return None;
    }
    if let Some((path, object)) = body.split_once('.') {
        return crate::cook_list::component(object).then_some(path);
    }
    Some(body)
}

fn sites(source: &FileContext, root: &str) -> Result<Vec<Location>, String> {
    let text = source.text().ok_or("expected UTF-8 C++ source")?;
    let tree = super::parse_cpp(text).ok_or("unavailable C++ parser")?;
    if tree.root_node().has_error() {
        return Err("incomplete C++ syntax".into());
    }
    let sites: Vec<_> = super::nodes(tree.root_node())
        .filter(|n| matches!(n.kind(), "init_declarator" | "call_expression"))
        .filter(|&n| {
            super::loader_argument(n, text).and_then(|arg| literal(arg, text)) == Some(root)
        })
        .map(|n| super::location(source, n))
        .collect();
    if sites.is_empty() {
        return Err("no exact loader literal for that package".into());
    }
    Ok(sites)
}

/// Require one spelling per ASCII identity. Do not resolve redirects, fold
/// Unicode package names or silently stitch two differently cased exports.
fn unambiguous<'a>(names: impl Iterator<Item = &'a str>) -> Result<(), String> {
    let mut known = BTreeMap::new();
    for name in names {
        if !name.is_ascii()
            || known
                .insert(name.to_ascii_lowercase(), name)
                .is_some_and(|old| old != name)
        {
            return Err(format!("unsupported or ambiguous package spelling: {name}"));
        }
    }
    Ok(())
}

/// Supply a trusted source snapshot, editor export and complete selection
/// report, with independent pins from the checkout and job. Missing outgoing
/// queries stop that branch, not confirmed paths on other branches.
pub fn trace(
    source: &FileContext,
    root: &str,
    scope: Scope,
    editor: &FileContext,
    cook: &FileContext,
) -> Result<Review, String> {
    if !root.starts_with("/Game/") || !cook_selection::package(root) {
        return Err("expected a portable /Game/ package".into());
    }
    let sites = sites(source, root)?;
    let (config, selected) = cook_selection::selected_game(&scope, cook)?;
    let rows = registry::hard_game(&scope.engine, &scope.revision, &editor.bytes)?;
    unambiguous(
        std::iter::once(root).chain(
            selected
                .iter()
                .chain(rows.keys())
                .chain(rows.values().flatten().flatten())
                .map(String::as_str),
        ),
    )?;
    let registry = Location::file(editor.rel_path.clone());
    let edges = rows.iter().flat_map(|(from, targets)| {
        targets.iter().flatten().map(|to| Edge {
            from: from.as_str(),
            to: to.as_str(),
            kind: crate::uasset::cycles::Dependency::EditorHardGame,
            guard: Guard::Always,
            site: registry.clone(),
        })
    });
    let graph = ConditionalGraph::new(Inventory::Partial, edges);
    let paths = graph.paths_from(&root, &(), |_| true);
    let package = |name: &str, parent| Package {
        parent,
        selection: if !cook_selection::package(name) {
            Selection::Unrepresentable
        } else if selected.contains(name) {
            Selection::Listed
        } else {
            Selection::NotListed
        },
        outgoing_known: rows.get(name).is_some_and(Option::is_some),
    };
    let mut packages = BTreeMap::from([(root.to_owned(), package(root, None))]);
    for edge in paths.tree_edges().filter(|e| e.to != root) {
        packages.insert(
            edge.to.to_owned(),
            package(edge.to, Some(edge.from.to_owned())),
        );
    }
    Ok(Review {
        scope,
        config,
        root: root.to_owned(),
        sites,
        packages,
        registry,
        cook: Location::file(cook.rel_path.clone()),
    })
}

#[cfg(test)]
mod tests;
