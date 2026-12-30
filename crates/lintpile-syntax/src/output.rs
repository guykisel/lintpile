//! Output evidence shared by language adapters, independent of the receiver.
use crate::{
    selected_path::{self, Step, Stop},
    SyntaxNode,
};
use lintpile_core::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// One print with a literal argument (content only), or a bare newline.
    Literal(Span),
    /// One compact serialization, not evidence of any particular schema.
    Serialized,
    /// One document, not necessarily one physical line.
    Pretty,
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
    /// If present, do not run normal end checks.
    pub stop: Option<Stop>,
    /// The single resolved call, when present. Events remain in execution order.
    pub call: Option<Span>,
}

pub(crate) fn span(node: &SyntaxNode<'_>) -> Span {
    let range = node.range();
    Span::new(range.start, range.end)
}

impl Trace {
    pub(crate) fn collect<'a>(
        entry: &SyntaxNode<'a>,
        mut classify: impl FnMut(&SyntaxNode<'a>) -> Option<Step<'a, Write>>,
        mut setup: impl FnMut(&SyntaxNode<'a>) -> Option<(SyntaxNode<'a>, selected_path::Path<Write>)>,
        recognize: impl Fn(&SyntaxNode<'a>) -> Option<Write>,
    ) -> Option<(Self, Vec<Write>)> {
        // One setup per invocation. No recursive expansion or repeated
        // multiplication of a large callee body by the number of calls.
        let mut call = None;
        let body = entry.field("body")?;
        let mut sites: Vec<_> = body.dfs().filter_map(|n| recognize(&n)).collect();
        let path = selected_path::follow(&body, |stmt| {
            if let Some(step) = classify(stmt) {
                return Some(step);
            }
            if call.is_some() {
                return None;
            }
            let (callee, helper) = setup(stmt)?;
            sites.extend(callee.dfs().filter_map(|n| recognize(&n)));
            call = Some(span(stmt));
            Some(Step::Apply(helper))
        });
        Some((
            Self {
                entry: span(&entry.field("name")?),
                writes: path.events,
                stop: path.stop,
                call,
            },
            sites,
        ))
    }
}
