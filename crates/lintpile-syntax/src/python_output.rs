//! Ordered print sites on one supplied Python entry path. Assumes ordinary
//! builtins, standard modules and successful serialization of plain data.
//! Stop at the first unknown effect: later statements need not execute.
use crate::{
    python_bindings::{Binding, Bindings},
    script::ScriptCall,
    SyntaxNode as Py,
};
use lintpile_core::Span;
use std::collections::BTreeMap;

pub use crate::output::{Line, Stream, Trace, Write};
use crate::{
    output::span,
    selected_path::{self, Step},
};

fn standard<'a>(bindings: &Bindings<'a>, name: &Py<'a>, module: &str) -> bool {
    let Binding::Import(id) = bindings.lookup(name) else {
        return false;
    };
    let Some(item) = id.parent() else {
        return false;
    };
    let Some(stmt) = item.parent() else {
        return false;
    };
    item.kind() == "dotted_name"
        && item.text() == module
        && stmt.kind() == "import_statement"
        && stmt.range().end <= name.range().start
        && stmt
            .parent()
            .is_some_and(|parent| parent.kind() == "module")
}

fn destination<'a>(bindings: &Bindings<'a>, keyword: &Py<'a>) -> Option<Stream> {
    if keyword.kind() != "keyword_argument" || keyword.field("name")?.text() != "file" {
        return None;
    }
    let value = keyword.field("value")?;
    if value.kind() != "attribute" || !standard(bindings, &value.field("object")?, "sys") {
        return None;
    }
    match value.field("attribute")?.text().as_ref() {
        "stderr" => Some(Stream::Stderr),
        "stdout" => Some(Stream::Stdout),
        _ => None,
    }
}

fn line<'a>(bindings: &Bindings<'a>, arg: Py<'a>) -> Option<Line> {
    if arg.kind() == "string" {
        let text = arg.text();
        // Reject interpolation, escapes, prefixes and triple quotes. Allow
        // double quotes inside a single-quoted literal containing JSON.
        let quote = text.chars().next()?;
        if !matches!(quote, '\'' | '"') || text[1..text.len() - 1].contains([quote, '\\']) {
            return None;
        }
        return Some(Line::Literal(Span::new(
            arg.range().start + 1,
            arg.range().end - 1,
        )));
    }
    let call = ScriptCall::from_node(arg)?;
    let module = call.api_root("json.dumps")?;
    if !standard(bindings, &module, "json")
        || call.argument(0)?.kind() != "identifier"
        || call.argument(2).is_some()
    {
        return None;
    }
    let Some(option) = call.argument(1) else {
        return Some(Line::Serialized);
    };
    if option.kind() != "keyword_argument" {
        return None;
    }
    let value = option.field("value")?;
    match option.field("name")?.text().as_ref() {
        "sort_keys" if matches!(value.kind().as_ref(), "true" | "false") => Some(Line::Serialized),
        "indent" if value.kind() == "integer" => Some(Line::Pretty),
        _ => None,
    }
}

fn write<'a>(bindings: &Bindings<'a>, stmt: &Py<'a>) -> Option<Write> {
    let mut parts = stmt.named_children().filter(|n| !n.is_extra());
    let call = ScriptCall::from_node(parts.next()?)?;
    let name = call.api_root("print")?;
    if call.node().field("arguments")?.kind() != "argument_list"
        || parts.next().is_some()
        || !matches!(bindings.lookup(&name), Binding::NotFound)
        || call.argument(2).is_some()
    {
        return None;
    }
    let site = span(call.node());
    let first = call.argument(0);
    let second = call.argument(1);
    let (arg, stream) = match (first, second) {
        (Some(kw), None) if kw.kind() == "keyword_argument" => (None, destination(bindings, &kw)?),
        (arg, Some(kw)) => (arg, destination(bindings, &kw)?),
        (arg, None) => (arg, Stream::Stdout),
    };
    let line = match arg {
        Some(arg) => line(bindings, arg)?,
        None => Line::Literal(Span::new(site.start, site.start)),
    };
    Some(Write { stream, line, site })
}

fn choice(condition: &Py<'_>, flags: &BTreeMap<String, bool>) -> Option<bool> {
    match condition.kind().as_ref() {
        "true" => Some(true),
        "false" => Some(false),
        "identifier" => flags.get(condition.text().as_ref()).copied(),
        "not_operator" => {
            let arg = condition.field("argument")?;
            (arg.kind() == "identifier").then_some(!*flags.get(arg.text().as_ref())?)
        }
        _ => None,
    }
}

// Cross a simple scalar initialization but never carry a flag past a write
// to that flag. Other assignments can call code or redirect a stream.
fn scalar_init(stmt: &Py<'_>, flags: &BTreeMap<String, bool>) -> bool {
    let mut parts = stmt.named_children().filter(|n| !n.is_extra());
    let Some(assign) = parts.next() else {
        return false;
    };
    assign.kind() == "assignment"
        && parts.next().is_none()
        && local_target(&assign, flags)
        && assign
            .field("right")
            .is_some_and(|rhs| matches!(rhs.kind().as_ref(), "integer" | "true" | "false" | "none"))
}

/// Select a unique undecorated module function. Flags are fixed Boolean
/// parameter values, not guesses about globals. The supported prefix cannot
/// reassign them. Missing or ambiguous entry evidence returns `None`.
pub fn trace(root: &Py<'_>, function: &str, flags: &BTreeMap<String, bool>) -> Option<Trace> {
    inspect(root, function, flags).map(|(trace, _)| trace)
}

/// The second result is syntactic evidence only, never a second execution trace.
pub fn inspect(
    root: &Py<'_>,
    function: &str,
    flags: &BTreeMap<String, bool>,
) -> Option<(Trace, Vec<Write>)> {
    let bindings = Bindings::collect(root)?;
    let mut entries = root
        .named_children()
        .filter_map(|n| {
            if n.kind() == "decorated_definition" {
                n.field("definition")
            } else {
                Some(n)
            }
        })
        .filter(|n| {
            n.kind() == "function_definition"
                && n.field("name").is_some_and(|name| name.text() == function)
        });
    let entry = entries.next()?;
    let params = entry.field("parameters")?;
    if entry.parent()?.kind() != "module"
        || entries.next().is_some()
        || !flags.keys().all(|flag| {
            flag.is_ascii()
                && params
                    .named_children()
                    .any(|p| p.kind() == "identifier" && p.text() == flag.as_str())
        })
    {
        return None;
    }
    Trace::collect(
        &entry,
        |stmt| classify(&bindings, stmt, flags),
        |stmt| {
            let helper = setup(&bindings, stmt, flags)?;
            if helper.node_id() == entry.node_id() {
                return None;
            }
            let local = BTreeMap::new();
            let body = helper.field("body")?;
            let path = selected_path::follow(&body, |item| {
                if item.kind() == "return_statement"
                    && item.named_children().any(|v| v.kind() == "identifier")
                {
                    return None;
                }
                classify(&bindings, item, &local)
            });
            Some((body, path))
        },
        |n| {
            if n.kind() == "expression_statement" {
                write(&bindings, n)
            } else {
                None
            }
        },
    )
}

fn plain_string(stmt: &Py<'_>) -> bool {
    let mut parts = stmt.named_children().filter(|n| !n.is_extra());
    parts
        .next()
        .is_some_and(|n| n.kind() == "string" && n.text().starts_with(['\'', '"']))
        && parts.next().is_none()
}

fn classify<'a>(
    bindings: &Bindings<'a>,
    stmt: &Py<'a>,
    flags: &BTreeMap<String, bool>,
) -> Option<Step<'a, Write>> {
    match stmt.kind().as_ref() {
        "pass_statement" => Some(Step::Preserve),
        "return_statement"
            if stmt
                .named_children()
                .all(|n| matches!(n.kind().as_ref(), "integer" | "none" | "identifier")) =>
        {
            Some(Step::Return)
        }
        "if_statement" => {
            if choice(&stmt.field("condition")?, flags)? {
                return Some(Step::Enter(stmt.field("consequence")?));
            }
            match stmt.field("alternative") {
                None => Some(Step::Preserve),
                Some(other) if other.kind() == "else_clause" => {
                    Some(Step::Enter(other.field("body")?))
                }
                Some(_) => None,
            }
        }
        "expression_statement" if scalar_init(stmt, flags) || plain_string(stmt) => {
            Some(Step::Preserve)
        }
        "expression_statement" => write(bindings, stmt).map(Step::Emit),
        _ => None,
    }
}

// Only a bare zero-argument call or simple local capture. Evaluating a
// receiver, arguments, annotation or setter could itself change output.
fn setup<'a>(
    bindings: &Bindings<'a>,
    stmt: &Py<'a>,
    flags: &BTreeMap<String, bool>,
) -> Option<Py<'a>> {
    if stmt.kind() != "expression_statement" {
        return None;
    }
    let mut parts = stmt.named_children().filter(|n| !n.is_extra());
    let expr = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let value = if expr.kind() == "assignment" {
        if !local_target(&expr, flags) {
            return None;
        }
        expr.field("right")?
    } else {
        expr
    };
    let call = ScriptCall::from_node(value)?;
    if call.argument(0).is_some() {
        return None;
    }
    let helper = bindings.module_function(&call.callee())?;
    if helper.field("parameters")?.text() != "()"
        || helper.children().any(|n| n.kind() == "async")
        || helper.dfs().any(|n| n.kind() == "yield")
    {
        return None;
    }
    Some(helper)
}

fn local_target(assign: &Py<'_>, flags: &BTreeMap<String, bool>) -> bool {
    assign.field("type").is_none()
        && assign.field("left").is_some_and(|id| {
            id.kind() == "identifier"
                && id.text().is_ascii()
                && !flags.contains_key(id.text().as_ref())
        })
}
