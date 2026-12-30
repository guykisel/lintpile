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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// One print with a literal argument (content only), or a bare newline.
    Literal(Span),
    /// Default `json.dumps` framing, not evidence of any particular schema.
    Serialized,
}

#[derive(Debug)]
pub struct Write {
    pub stream: Stream,
    pub line: Line,
    pub site: Span,
}

#[derive(Debug)]
pub struct Trace {
    pub entry: Span,
    pub writes: Vec<Write>,
    /// If present the trace is only a prefix. Do not run end checks.
    pub stopped_at: Option<Span>,
}

fn span(node: &Py<'_>) -> Span {
    let range = node.range();
    Span::new(range.start, range.end)
}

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
    (standard(bindings, &module, "json")
        && call.argument(0)?.kind() == "identifier"
        && call.argument(1).is_none())
    .then_some(Line::Serialized)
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
        && assign.field("type").is_none()
        && assign.field("left").is_some_and(|id| {
            id.kind() == "identifier"
                && id.text().is_ascii()
                && !flags.contains_key(id.text().as_ref())
        })
        && assign
            .field("right")
            .is_some_and(|rhs| matches!(rhs.kind().as_ref(), "integer" | "true" | "false" | "none"))
}

/// Select a unique undecorated module function. Flags are fixed Boolean
/// parameter values, not guesses about globals. The supported prefix cannot
/// reassign them. Missing or ambiguous entry evidence returns `None`.
pub fn trace(root: &Py<'_>, function: &str, flags: &BTreeMap<String, bool>) -> Option<Trace> {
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
    let mut result = Trace {
        entry: span(&entry.field("name")?),
        writes: Vec::new(),
        stopped_at: None,
    };
    let mut stack = vec![entry.field("body")?];
    while let Some(stmt) = stack.pop() {
        match stmt.kind().as_ref() {
            "block" => {
                let start = stack.len();
                stack.extend(stmt.named_children().filter(|n| !n.is_extra()));
                stack[start..].reverse();
            }
            "pass_statement" => (),
            "return_statement"
                if stmt
                    .named_children()
                    .all(|n| matches!(n.kind().as_ref(), "integer" | "none" | "identifier")) =>
            {
                break
            }
            "if_statement" => {
                if let Some(taken) = choice(&stmt.field("condition")?, flags) {
                    if taken {
                        stack.push(stmt.field("consequence")?);
                        continue;
                    }
                    let Some(other) = stmt.field("alternative") else {
                        continue;
                    };
                    if other.kind() == "else_clause" {
                        stack.push(other.field("body")?);
                        continue;
                    }
                }
                result.stopped_at = Some(span(&stmt));
                break;
            }
            "expression_statement" if scalar_init(&stmt, flags) => (),
            "expression_statement" if let Some(event) = write(&bindings, &stmt) => {
                result.writes.push(event);
            }
            _ => {
                result.stopped_at = Some(span(&stmt));
                break;
            }
        }
    }
    Some(result)
}
