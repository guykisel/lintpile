//! Rust output on the normal success path. Like `rust_command`, requires the
//! caller to establish active code and API identities. Assumes standard print
//! macros, ordinary `serde_json` serialization of plain data and inert drops.
use crate::{
    node_has_error,
    output::{span, Line, Stream, Trace, Write},
    rust_command::plain,
    selected_path::Step,
    SyntaxNode as Rs,
};
use ast_grep_language::SupportLang;
use lintpile_core::Span;
use std::collections::BTreeMap;

/// One top-level function. Flags select immutable Boolean arguments. The
/// returned site inventory describes spellings, not reachability.
pub fn inspect(
    root: &Rs<'_>,
    function: &str,
    flags: &BTreeMap<String, bool>,
) -> Option<(Trace, Vec<Write>)> {
    if root.lang() != &SupportLang::Rust || root.kind() != "source_file" || node_has_error(root) {
        return None;
    }
    // Bare print macros are part of the input contract, but a visible
    // redefinition is direct counterevidence. Do not try to expand it.
    if root.dfs().any(|n| {
        n.kind() == "macro_definition"
            && n.field("name")
                .is_some_and(|id| matches!(id.text().as_ref(), "println" | "eprintln"))
    }) {
        return None;
    }
    let mut entries = root.named_children().filter(|n| {
        n.kind() == "function_item" && n.field("name").is_some_and(|id| id.text() == function)
    });
    let entry = entries.next()?;
    let params = entry.field("parameters")?;
    if entries.next().is_some()
        || !flags.keys().all(|flag| {
            params.named_children().any(|p| {
                p.kind() == "parameter"
                    && p.field("pattern")
                        .is_some_and(|id| id.kind() == "identifier" && id.text() == flag.as_str())
                    && p.field("type").is_some_and(|ty| ty.text() == "bool")
                    && !p.named_children().any(|n| n.kind() == "mutable_specifier")
            })
        })
    {
        return None;
    }
    let path = Trace::collect(&entry, |stmt| classify(stmt, flags))?;
    let sites = entry
        .field("body")?
        .dfs()
        .filter(|n| n.kind() == "macro_invocation")
        .filter_map(|n| write(&n))
        .collect();
    Some((path, sites))
}

fn classify<'a>(stmt: &Rs<'a>, flags: &BTreeMap<String, bool>) -> Option<Step<'a, Write>> {
    let expr = if stmt.kind() == "expression_statement" {
        stmt.named_children().find(|n| !n.is_extra())?
    } else {
        stmt.clone()
    };
    match expr.kind().as_ref() {
        "macro_invocation" => write(&expr).map(Step::Emit),
        // Normal Result tail only, not an arbitrary Ok(...) payload.
        "call_expression" if expr.text() == "Ok(())" && stmt.kind() == "call_expression" => {
            Some(Step::Preserve)
        }
        "return_expression" if expr.named_children().all(|n| n.is_extra()) => Some(Step::Return),
        "let_declaration" => {
            let id = expr.field("pattern")?;
            (id.kind() == "identifier"
                && id.text().is_ascii()
                && !id.text().starts_with("r#")
                && !flags.contains_key(id.text().as_ref())
                && expr.field("type").is_none()
                && expr.field("alternative").is_none()
                && matches!(
                    expr.field("value")?.kind().as_ref(),
                    "integer_literal" | "boolean_literal"
                ))
            .then_some(Step::Preserve)
        }
        "if_expression" => {
            let condition = expr.field("condition")?;
            let taken = match condition.kind().as_ref() {
                "boolean_literal" => condition.text() == "true",
                "identifier" => *flags.get(condition.text().as_ref())?,
                _ => return None,
            };
            if taken {
                return Some(Step::Enter(expr.field("consequence")?));
            }
            let Some(other) = expr.field("alternative") else {
                return Some(Step::Preserve);
            };
            let block = other.named_children().find(|n| !n.is_extra())?;
            (block.kind() == "block").then_some(Step::Enter(block))
        }
        _ => None,
    }
}

fn write(node: &Rs<'_>) -> Option<Write> {
    let stream = match node.field("macro")?.text().as_ref() {
        "println" | "std::println" => Stream::Stdout,
        "eprintln" | "std::eprintln" => Stream::Stderr,
        _ => return None,
    };
    let args = node.named_children().find(|n| n.kind() == "token_tree")?;
    let site = span(node);
    let tokens: Vec<_> = args.children().filter(|n| !n.is_extra()).collect();
    let line = match tokens.as_slice() {
        [_, _] => Line::Literal(Span::new(site.start, site.start)),
        [_, format, _] if !plain(format)?.contains(['{', '}', '\n']) => {
            Line::Literal(Span::new(format.range().start + 1, format.range().end - 1))
        }
        [_, format, comma, module, scope, method, arg, question, _]
            if plain(format)? == "{}"
                && comma.kind() == ","
                && module.text() == "serde_json"
                && scope.kind() == "::"
                && question.kind() == "?"
                && payload(arg) =>
        {
            match method.text().as_ref() {
                "to_string" => Line::Serialized,
                "to_string_pretty" => Line::Pretty,
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(Write { stream, line, site })
}

// Exactly one identifier or its shared borrow, not a call or a projection.
fn payload(arg: &Rs<'_>) -> bool {
    if arg.kind() != "token_tree" {
        return false;
    }
    let tokens: Vec<_> = arg.children().filter(|n| !n.is_extra()).collect();
    match tokens.as_slice() {
        [open, id, close] | [open, _, id, close]
            if open.kind() == "(" && id.kind() == "identifier" && close.kind() == ")" =>
        {
            tokens.len() == 3 || tokens[1].kind() == "&"
        }
        _ => false,
    }
}
