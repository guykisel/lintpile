//! Match written Rust path prefixes, not resolved definitions or macro expansions.
use lintpile_core::{Diagnostic, FileContext, ForbiddenImportRule, Span};
use tree_sitter::Node;

use super::import_diagnostic;

// Walk left from the requested component, then out through enclosing use lists.
// Stop at a shared prefix: `use std::fs::{read, write}` has one `std::fs`.
fn matches(mut node: Node<'_>, text: &str, pattern: &str) -> bool {
    let mut parts = pattern.trim_start_matches("::").rsplit("::");
    loop {
        let mut path = node;
        loop {
            let name = path.child_by_field_name("name").unwrap_or(path);
            let spelling = &text[name.byte_range()];
            if parts.next() != Some(spelling.strip_prefix("r#").unwrap_or(spelling)) {
                return false;
            }
            let Some(left) = path.child_by_field_name("path") else {
                break;
            };
            path = left;
        }
        // Only a use list contributes an implicit prefix. An alias never does.
        let mut parent = node.parent();
        while let Some(wrapper) = parent.filter(|p| {
            matches!(
                p.kind(),
                "scoped_identifier"
                    | "scoped_type_identifier"
                    | "use_as_clause"
                    | "scoped_use_list"
                    | "use_wildcard"
            )
        }) {
            parent = wrapper.parent();
        }
        let Some(group) = parent
            .filter(|p| p.kind() == "use_list")
            .and_then(|list| list.parent())
            .filter(|p| p.kind() == "scoped_use_list")
        else {
            break;
        };
        let Some(prefix) = group.child_by_field_name("path") else {
            return false;
        };
        node = prefix;
    }
    parts.next().is_none()
}

fn candidate(node: Node<'_>) -> bool {
    match node.kind() {
        "scoped_identifier" | "scoped_type_identifier" => true,
        "identifier" => node.parent().is_some_and(|parent| match parent.kind() {
            "use_list" | "use_declaration" | "use_wildcard" => true,
            "scoped_identifier"
            | "scoped_type_identifier"
            | "use_as_clause"
            | "scoped_use_list" => parent.child_by_field_name("path") == Some(node),
            _ => false,
        }),
        _ => false,
    }
}

pub(super) fn check(
    ctx: &FileContext,
    text: &str,
    rules: &[&ForbiddenImportRule],
    out: &mut Vec<Diagnostic>,
) {
    // Even grouped or raw identifiers must spell the first component.
    if !rules.iter().flat_map(|rule| &rule.patterns).any(|pattern| {
        text.contains(
            pattern
                .trim_start_matches("::")
                .split("::")
                .next()
                .unwrap_or_default(),
        )
    }) {
        return;
    }
    let mut parser = tree_sitter::Parser::new();
    if parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .is_err()
    {
        return;
    }
    let Some(tree) = parser.parse(text, None) else {
        return;
    };
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if candidate(node) && !node.has_error() {
            report_paths(ctx, text, node, rules, out);
        }
        if !cursor.goto_first_child() {
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return;
                }
            }
        }
    }
}

fn report_paths(
    ctx: &FileContext,
    text: &str,
    node: Node<'_>,
    rules: &[&ForbiddenImportRule],
    out: &mut Vec<Diagnostic>,
) {
    for rule in rules {
        for pat in &rule.patterns {
            if matches(node, text, pat) {
                out.push(import_diagnostic(
                    ctx,
                    rule,
                    pat,
                    Span::new(node.start_byte(), node.end_byte()),
                    &text[node.byte_range()],
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ArchLinter;
    use lintpile_core::{ImportMode, Linter, LintpileConfig};

    #[test]
    fn paths_respect_components_groups_and_scope() {
        let mut cfg = LintpileConfig::default();
        cfg.linters
            .arch
            .forbidden_imports
            .push(ForbiddenImportRule {
                mode: ImportMode::RustPath,
                name: None,
                files: vec!["**".into()],
                exclude: vec!["skip.rs".into()],
                patterns: vec!["std::fs".into()],
                message: "boundary".into(),
                hint: None,
            });
        let source = r#"use std /*gap*/ :: fs; use std::{fs as disk, io, fs::read};
use std::fs::{read, write}; use other::{std::fs}; use std::{io as fs};
use std::r#fs; use std::r#fsExtra;
use std::fsExtra; use other::std::fs; // std::fs
/*
std::fs
*/
const S:&str="std::fs";
fn f(){std::fs::read(x); ::std::fs::write(x,y); let x: std::fs::File;}
"#;
        for file in ["skip.rs", "x.txt", "lib.rs"] {
            let ctx = FileContext::from_bytes(file.into(), file.into(), source.as_bytes().to_vec());
            let hits = ArchLinter.check_file(&ctx, &cfg);
            if file != "lib.rs" {
                assert!(hits.is_empty(), "unexpected: {hits:?}");
                continue;
            }
            let spans: Vec<_> = hits
                .iter()
                .map(|d| ctx.snippet(d.location.span.unwrap()).unwrap())
                .collect();
            assert_eq!(
                spans,
                [
                    "std /*gap*/ :: fs",
                    "fs",
                    "fs",
                    "std::fs",
                    "std::r#fs",
                    "std::fs",
                    "::std::fs",
                    "std::fs"
                ]
            );
        }
    }
}
