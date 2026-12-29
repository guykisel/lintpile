//! Evidence about two written C# operands, not a proof of redundant evaluation.
//! Even an unchanged parameter can invoke a different implicit conversion at
//! each use. Neither conversions, object state nor operator behavior are resolved.
use crate::SyntaxNode;
use ast_grep_language::SupportLang;
use lintpile_core::Span;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consumption {
    /// A zero-argument `.Dequeue()` or `.Pop()` spelling, not a resolved method.
    Direct,
    Nested(Span),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Operand {
    pub span: Span,
    pub consumption: Option<Consumption>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    DifferentSyntax,
    SameLiteral,
    /// Simple by-value parameter. Report the first direct assignment site
    /// between these reads, if any. Source order is not execution order.
    Parameter {
        declaration: Span,
        written_type: Span,
        assignment: Option<Span>,
    },
    /// Same spelling without sufficient evidence of a binding.
    Unresolved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub first: Operand,
    pub second: Operand,
    pub evidence: Evidence,
}

fn span(node: &SyntaxNode<'_>) -> Span {
    let bytes = node.range();
    Span::new(bytes.start, bytes.end)
}

fn consumes(call: &SyntaxNode<'_>) -> bool {
    call.kind() == "invocation_expression"
        && call.field("function").is_some_and(|f| {
            f.kind() == "member_access_expression"
                && f.field("name")
                    .is_some_and(|name| matches!(name.text().as_ref(), "Dequeue" | "Pop"))
        })
        && call
            .field("arguments")
            .is_some_and(|args| !args.children().any(|child| child.kind() == "argument"))
}

fn operand(node: &SyntaxNode<'_>) -> Operand {
    let consumption = node.dfs().find(consumes).map(|call| {
        if node.node_id() == call.node_id() {
            Consumption::Direct
        } else {
            Consumption::Nested(span(&call))
        }
    });
    Operand {
        span: span(node),
        consumption,
    }
}

struct Parameter {
    declaration: Span,
    written_type: Span,
    assignments: Vec<Span>,
}

/// One pass per supplied method, shared across caller-selected pairs. Reject
/// recovered trees; keep syntax evidence when binding is unsupported.
pub struct MethodReads<'a> {
    body: SyntaxNode<'a>,
    parameters: HashMap<String, Parameter>,
}

fn field(parent: &SyntaxNode<'_>, key: &str, id: &SyntaxNode<'_>) -> bool {
    parent
        .field(key)
        .is_some_and(|n| n.node_id() == id.node_id())
}

fn plain_value<'a>(argument: &SyntaxNode<'a>) -> Option<SyntaxNode<'a>> {
    let mut children = argument.children().filter(|n| n.kind() != "comment");
    let value = children.next()?;
    children.next().is_none().then_some(value)
}

/// The zero-based written argument of a call or indexer. Reject named and
/// modified arguments rather than returning a label or discarding `ref`.
/// This is not a mapping from argument positions to formal parameters.
pub fn argument<'a>(list: &SyntaxNode<'a>, index: usize) -> Option<SyntaxNode<'a>> {
    if *list.lang() != SupportLang::CSharp
        || !matches!(
            list.kind().as_ref(),
            "argument_list" | "bracketed_argument_list"
        )
        || list.get_inner_node().has_error()
    {
        return None;
    }
    plain_value(
        &list
            .children()
            .filter(|n| n.kind() == "argument")
            .nth(index)?,
    )
}

fn plain_read(id: &SyntaxNode<'_>) -> bool {
    let Some(parent) = id.parent() else {
        return false;
    };
    match parent.kind().as_ref() {
        "argument" => plain_value(&parent).is_some_and(|value| value.node_id() == id.node_id()),
        "member_access_expression" | "element_access_expression" => {
            field(&parent, "expression", id)
        }
        _ => false,
    }
}

fn bindings(method: &SyntaxNode<'_>, body: &SyntaxNode<'_>) -> Option<HashMap<String, Parameter>> {
    let mut parameters = HashMap::new();
    for parameter in method
        .field("parameters")?
        .children()
        .filter(|n| n.kind() == "parameter")
    {
        let name = parameter.field("name")?;
        if parameter.children().any(|n| n.kind() == "modifier") {
            continue;
        }
        let data = Parameter {
            declaration: span(&name),
            written_type: span(&parameter.field("type")?),
            assignments: Vec::new(),
        };
        if parameters.insert(name.text().into_owned(), data).is_some() {
            return None;
        }
    }
    for node in body.dfs() {
        let kind = node.kind();
        if kind.starts_with("preproc_")
            || matches!(
                kind.as_ref(),
                "lambda_expression"
                    | "anonymous_method_expression"
                    | "local_function_statement"
                    | "query_expression"
                    | "for_statement"
                    | "foreach_statement"
                    | "while_statement"
                    | "do_statement"
                    | "goto_statement"
                    | "unsafe_statement"
            )
        {
            return None;
        }
        if kind != "identifier" {
            continue;
        }
        let name = node.text();
        // Verbatim names and Unicode escapes may alias a plain spelling.
        if !name.is_ascii() || name.contains(['@', '\\']) {
            return None;
        }
        let Some(parameter) = parameters.get_mut(name.as_ref()) else {
            continue;
        };
        if plain_read(&node) {
            continue;
        }
        let parent = node.parent()?;
        if parent.kind() == "assignment_expression"
            && field(&parent, "left", &node)
            && parent.parent()?.kind() == "expression_statement"
        {
            parameter.assignments.push(span(&node));
        } else {
            // Includes ref/out, increments, shadowing and unsupported escapes.
            parameters.remove(name.as_ref());
        }
    }
    Some(parameters)
}

impl<'a> MethodReads<'a> {
    pub fn collect(method: &SyntaxNode<'a>) -> Option<Self> {
        if *method.lang() != SupportLang::CSharp
            || method.kind() != "method_declaration"
            || method.root().root().get_inner_node().has_error()
        {
            return None;
        }
        let body = method.field("body")?;
        let parameters = bindings(method, &body).unwrap_or_default();
        Some(Self { body, parameters })
    }

    /// Supply expression nodes, not argument wrappers, in nonoverlapping source
    /// order. Compare receivers and keys separately. Spans belong to this tree.
    pub fn compare<'b>(&self, first: &SyntaxNode<'b>, second: &SyntaxNode<'b>) -> Option<Pair> {
        if ![first, second].iter().all(|n| {
            std::ptr::eq(n.get_doc(), self.body.get_doc())
                && n.range().start >= self.body.range().start
                && n.range().end <= self.body.range().end
        }) || first.range().end > second.range().start
        {
            return None;
        }
        let evidence = if first.kind() != second.kind() || first.text() != second.text() {
            Evidence::DifferentSyntax
        } else {
            match first.kind().as_ref() {
                "integer_literal"
                | "real_literal"
                | "character_literal"
                | "string_literal"
                | "verbatim_string_literal"
                | "boolean_literal"
                | "null_literal" => Evidence::SameLiteral,
                "identifier" if plain_read(first) && plain_read(second) => self
                    .parameters
                    .get(first.text().as_ref())
                    .map_or(Evidence::Unresolved, |p| Evidence::Parameter {
                        declaration: p.declaration,
                        written_type: p.written_type,
                        assignment: p.assignments.iter().copied().find(|write| {
                            write.start >= first.range().end && write.end <= second.range().start
                        }),
                    }),
                _ => Evidence::Unresolved,
            }
        };
        Some(Pair {
            first: operand(first),
            second: operand(second),
            evidence,
        })
    }
}
