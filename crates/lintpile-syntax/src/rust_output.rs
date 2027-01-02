//! Rust output on the normal success path. Like `rust_command`, requires the
//! caller to establish active code and API identities. Assumes standard print
//! macros, ordinary `serde_json` serialization of plain data and inert drops.
use crate::{
    node_has_error,
    output::{Line, Stream, Trace, Write},
    rust_command::plain,
    selected_path::{self, Step},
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
    Trace::collect(
        &entry,
        |stmt| classify(stmt, flags),
        |stmt| {
            let (helper, handling) = setup(root, stmt, flags)?;
            if helper.node_id() == entry.node_id() {
                return None;
            }
            let local = BTreeMap::new();
            let body = helper.field("body")?;
            let mut returned = false;
            let mut path = selected_path::follow(&body, |item| {
                if let Some(step) = outcome(item, &body, handling) {
                    returned = true;
                    return Some(step);
                }
                let step = classify(item, &local)?;
                (!(handling == Handling::Propagate && matches!(step, Step::Return))).then_some(step)
            });
            if handling == Handling::Propagate && !returned && path.stop.is_none() {
                path.stop = Some(selected_path::Stop::Unknown(Span::from(body.range())));
            }
            Some((body, path))
        },
        |n| {
            if n.kind() == "macro_invocation" {
                write(n)
            } else {
                None
            }
        },
    )
}

fn classify<'a>(stmt: &Rs<'a>, flags: &BTreeMap<String, bool>) -> Option<Step<'a, Write>> {
    let expr = expression(stmt)?;
    match expr.kind().as_ref() {
        "macro_invocation" => write(&expr).map(Step::Emit),
        // Normal Result tail only, not an arbitrary Ok(...) payload.
        "call_expression" if expr.text() == "Ok(())" && stmt.kind() == "call_expression" => {
            Some(Step::Preserve)
        }
        "return_expression" if expr.named_children().all(|n| n.is_extra()) => Some(Step::Return),
        "let_declaration" => {
            (local_target(&expr, flags) && scalar(&expr.field("value")?)).then_some(Step::Preserve)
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
    let site = Span::from(node.range());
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Handling {
    Plain,
    Propagate,
}

// A module-qualified call cannot resolve to a same-name parameter or local.
// Restrict this to ordinary functions without generics or async dispatch.
fn setup<'a>(
    root: &Rs<'a>,
    stmt: &Rs<'a>,
    flags: &BTreeMap<String, bool>,
) -> Option<(Rs<'a>, Handling)> {
    let expr = match stmt.kind().as_ref() {
        "let_declaration" if local_target(stmt, flags) => stmt.field("value")?,
        "expression_statement" => expression(stmt)?,
        _ => return None,
    };
    let (call, handling) = if expr.kind() == "try_expression" {
        (
            expr.named_children().find(|n| !n.is_extra())?,
            Handling::Propagate,
        )
    } else {
        (expr, Handling::Plain)
    };
    if call.kind() != "call_expression" || call.field("arguments")?.text() != "()" {
        return None;
    }
    let target = call.field("function")?;
    if target.kind() != "scoped_identifier" || target.field("path")?.text() != "self" {
        return None;
    }
    let name = target.field("name")?;
    let mut candidates = root.named_children().filter(|n| {
        n.kind() == "function_item" && n.field("name").is_some_and(|id| id.text() == name.text())
    });
    let helper = candidates.next()?;
    if candidates.next().is_some()
        || helper.field("parameters")?.text() != "()"
        || helper.field("type_parameters").is_some()
        || helper
            .named_children()
            .any(|n| n.kind() == "function_modifiers")
    {
        return None;
    }
    Some((helper, handling))
}

// For `?`, accept only an explicit standard Result constructor with an
// inert payload. Neither an arbitrary Result nor a helper name proves Ok.
fn outcome<'a>(item: &Rs<'a>, body: &Rs<'a>, handling: Handling) -> Option<Step<'a, Write>> {
    let expr = expression(item)?;
    let value = if expr.kind() == "return_expression" {
        expr.named_children().find(|n| !n.is_extra())?
    } else if item.kind() == "expression_statement" || item.parent()?.node_id() != body.node_id() {
        return None;
    } else {
        expr
    };
    if handling == Handling::Plain {
        return scalar(&value).then_some(Step::Return);
    }
    if value.kind() != "call_expression" {
        return None;
    }
    let args = value.field("arguments")?;
    let mut payload = args.named_children().filter(|n| !n.is_extra());
    if !scalar(&payload.next()?) || payload.next().is_some() {
        return None;
    }
    match value.field("function")?.text().as_ref() {
        "Ok" => Some(Step::Return),
        "Err" => Some(Step::Fail),
        _ => None,
    }
}

fn scalar(value: &Rs<'_>) -> bool {
    matches!(
        value.kind().as_ref(),
        "integer_literal" | "boolean_literal" | "unit_expression"
    )
}

fn local_target(expr: &Rs<'_>, flags: &BTreeMap<String, bool>) -> bool {
    expr.field("pattern").is_some_and(|id| {
        id.kind() == "identifier"
            && id.text().is_ascii()
            && !id.text().starts_with("r#")
            && !flags.contains_key(id.text().as_ref())
    }) && expr.field("type").is_none()
        && expr.field("alternative").is_none()
}

fn expression<'a>(stmt: &Rs<'a>) -> Option<Rs<'a>> {
    if stmt.kind() == "expression_statement" {
        stmt.named_children().find(|n| !n.is_extra())
    } else {
        Some(stmt.clone())
    }
}
