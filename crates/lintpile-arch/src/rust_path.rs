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
        // Bare braces carry no components. Only the enclosing scoped
        // group can supply a prefix, and `::{...}` has none.
        while let Some(list) = parent.filter(|p| p.kind() == "use_list") {
            parent = list.parent();
        }
        let Some(prefix) = parent
            .filter(|p| p.kind() == "scoped_use_list")
            .and_then(|group| group.child_by_field_name("path"))
        else {
            break;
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
    let mut shadowed = false;
    let mut invocations = Vec::new();
    visit(tree.root_node(), |node| {
        match node.kind() {
            "macro_definition" => {
                shadowed |= node.child_by_field_name("name").is_some_and(|name| {
                    text[name.byte_range()].trim_start_matches("r#") == "matches"
                });
            }
            // Abstain on potential imports file-wide rather than resolve scopes.
            "use_declaration" => {
                visit(node, |part| {
                    shadowed |= part.kind() == "use_wildcard"
                        || (part.kind() == "identifier"
                            && text[part.byte_range()].trim_start_matches("r#") == "matches");
                });
            }
            "macro_invocation" if !node.has_error() => {
                if let Some(name) = node.child_by_field_name("macro") {
                    match &text[name.byte_range()] {
                        "matches" => invocations.push((node, true)),
                        "std::matches" | "core::matches" | "::std::matches" | "::core::matches" => {
                            invocations.push((node, false));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        report_paths(ctx, text, node, 0, rules, out);
    });
    for (invocation, bare) in invocations {
        if bare && shadowed {
            continue;
        }
        let Some((fragment, offset)) = matches_fragment(invocation, text) else {
            continue;
        };
        let Some(parsed) = parser.parse(&fragment, None) else {
            continue;
        };
        if let Some(value) = match_value(parsed.root_node()) {
            visit(value, |node| {
                report_paths(ctx, &fragment, node, offset, rules, out);
            });
        }
    }
}

// Parse one standard matches! shape as a real Rust match, without expanding
// macros. Token trees keep nested commas together. Reject extra separators
// (including ambiguous ungrouped generic arguments) rather than guessing.
fn matches_fragment(node: Node<'_>, text: &str) -> Option<(String, usize)> {
    let mut cursor = node.walk();
    let args = node
        .named_children(&mut cursor)
        .find(|n| n.kind() == "token_tree")?;
    let mut cursor = args.walk();
    let mut tokens = args.children(&mut cursor).filter(|n| !n.is_extra());
    let start = tokens.next()?.end_byte();
    let comma = tokens.find(|n| n.kind() == ",")?;
    let end = tokens.find(|n| matches!(n.kind(), "," | ")" | "]" | "}"))?;
    if end.kind() == "," && !matches!(tokens.next()?.kind(), ")" | "]" | "}") {
        return None;
    }
    let expr = &text[start..comma.start_byte()];
    let pattern = &text[comma.end_byte()..end.start_byte()];
    // Only the expression is inspected, so its bytes need one constant shift.
    let prefix = "match ";
    Some((
        format!("{prefix}{expr}{{{pattern} => ()}}"),
        start.checked_sub(prefix.len())?,
    ))
}

fn match_value(root: Node<'_>) -> Option<Node<'_>> {
    // A malformed argument can complete the match early or add an arm.
    // Accept only one unrecovered expression with exactly one arm.
    if root.has_error() || root.named_child_count() != 1 {
        return None;
    }
    let expression = root.named_child(0)?.named_child(0)?;
    if expression.kind() != "match_expression" {
        return None;
    }
    let body = expression.child_by_field_name("body")?;
    let mut cursor = body.walk();
    if body
        .named_children(&mut cursor)
        .filter(|n| !n.is_extra())
        .count()
        != 1
    {
        return None;
    }
    expression.child_by_field_name("value")
}

fn visit<'a>(root: Node<'a>, mut inspect: impl FnMut(Node<'a>)) {
    let mut cursor = root.walk();
    loop {
        inspect(cursor.node());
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
    offset: usize,
    rules: &[&ForbiddenImportRule],
    out: &mut Vec<Diagnostic>,
) {
    if !candidate(node) || node.has_error() {
        return;
    }
    for rule in rules {
        for pat in &rule.patterns {
            if matches(node, text, pat) {
                out.push(import_diagnostic(
                    ctx,
                    rule,
                    pat,
                    Span::new(offset + node.start_byte(), offset + node.end_byte()),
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

    fn policy(pattern: &str) -> LintpileConfig {
        let mut cfg = LintpileConfig::default();
        cfg.linters
            .arch
            .forbidden_imports
            .push(ForbiddenImportRule {
                mode: ImportMode::RustPath,
                name: None,
                files: vec!["**".into()],
                exclude: vec!["skip.rs".into()],
                patterns: vec![pattern.into()],
                message: "boundary".into(),
                hint: None,
            });
        cfg
    }

    #[test]
    fn use_groups_preserve_written_prefixes() {
        for (pattern, clause, expected) in [
            ("std::fs", "std::{{fs as disk}}", Some("fs")),
            ("std::fs", "std::{{{r#fs}}}", Some("r#fs")),
            ("std::fs", "other::{{std::fs}}", None),
            ("std::fs", "std::{{io as fs}}", None),
            ("std::env::var", "std::{{env::{{var}}}}", Some("var")),
            ("std::env::var", "other::{{std::{{env::var}}}}", None),
            ("std::fs", "::{std::fs}", Some("std::fs")),
            ("std::fs", "{::std::fs}", Some("::std::fs")),
            ("std::fs", "::{{std::fs::{read, write}}}", Some("std::fs")),
            ("std::fs", "::{std::io as fs}", None),
        ] {
            let source = format!("/* α */ use {clause};");
            let ctx =
                FileContext::from_bytes("lib.rs".into(), "lib.rs".into(), source.into_bytes());
            let hits = ArchLinter.check_file(&ctx, &policy(pattern));
            let spans: Vec<_> = hits
                .iter()
                .map(|d| ctx.snippet(d.location.span.unwrap()).unwrap())
                .collect();
            assert_eq!(spans, expected.as_slice(), "{clause}");
        }
    }

    #[test]
    fn matches_is_not_a_general_token_search() {
        let cfg = policy("std::fs");
        for (source, count) in [
            ("matches!(std::fs::read(p), Ok(_))", 1),
            ("::core::matches![std::fs::read(p), Ok(_) | Err(_),]", 1),
            ("matches!((std::fs::read(p), std::fs::read(q)), (_, _))", 2),
            ("matches!(stringify!(std::fs::read(p)), _)", 0),
            ("stringify!(matches!(std::fs::read(p), Ok(_)))", 0),
            (r#"matches!("std::fs::read(p)", _)"#, 0),
            ("matches!(value /* std::fs::read(p) */, _)", 0),
            ("matches!(value, std::fs::Marker)", 0),
            ("matches!(std::fs::read(p), )", 0),
            ("matches!(std::fs::read(p), _, extra)", 0),
            ("matches!(std::fs::read(p), _ => {} _)", 0),
            ("matches!(std::fs::read(p) { _ => () }; match q, _)", 0),
            ("matches!(std::fs::read(p), _ if )", 0),
            ("use other::matcher /* comment */; matches!(std::fs::read(p), _)", 1),
            ("use other::*; matches!(std::fs::read(p), _)", 0),
            ("use other::*; std::matches!(std::fs::read(p), _)", 1),
            ("other::matches!(std::fs::read(p), _)", 0),
            ("macro_rules! matches { ($e:expr, $p:pat) => { false } } matches!(std::fs::read(p), _)", 0),
            ("use other::ignore as matches; matches!(std::fs::read(p), _)", 0),
        ] {
            let code = format!("fn f() {{ {source}; }}");
            let ctx = FileContext::from_bytes("lib.rs".into(), "lib.rs".into(), code.into_bytes());
            let hits = ArchLinter.check_file(&ctx, &cfg);
            assert_eq!(hits.len(), count, "{source}");
        }
    }

    #[test]
    fn paths_respect_components_groups_and_scope() {
        let cfg = policy("std::fs");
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
