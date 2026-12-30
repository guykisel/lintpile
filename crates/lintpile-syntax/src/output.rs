//! Output evidence shared by language adapters, independent of the receiver.
use crate::{
    selected_path::{self, Step},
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
    /// If present the trace is only a prefix. Do not run end checks.
    pub stopped_at: Option<Span>,
}

pub(crate) fn span(node: &SyntaxNode<'_>) -> Span {
    let range = node.range();
    Span::new(range.start, range.end)
}

impl Trace {
    pub(crate) fn collect<'a>(
        entry: &SyntaxNode<'a>,
        classify: impl FnMut(&SyntaxNode<'a>) -> Option<Step<'a, Write>>,
    ) -> Option<Self> {
        let (writes, stopped_at) = selected_path::walk(&entry.field("body")?, classify);
        Some(Self {
            entry: span(&entry.field("name")?),
            writes,
            stopped_at,
        })
    }
}
