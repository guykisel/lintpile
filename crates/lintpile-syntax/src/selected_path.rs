//! Follow one selected statement path, not all feasible branches. Use a graph
//! instead when facts must be joined or execution can revisit a statement.
use crate::SyntaxNode;
use lintpile_core::Span;

/// The adapter accounts for the entire operation, including operand effects.
pub enum Step<'tree, E> {
    Preserve,
    Emit(E),
    /// A selected, strictly nested statement block. Resume after the parent.
    Enter(SyntaxNode<'tree>),
    Return,
    /// Apply a resolved callee in place. A normal return resumes the caller.
    Apply(Path<E>),
    /// A known failure propagated by this invocation, not a normal return.
    Fail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Unknown(Span),
    Failed(Span),
}

impl Stop {
    pub fn site(self) -> Span {
        match self {
            Self::Unknown(site) | Self::Failed(site) => site,
        }
    }
}

#[derive(Debug)]
pub struct Path<E> {
    pub events: Vec<E>,
    /// No stop means the selected path returned normally or fell through.
    pub stop: Option<Stop>,
}

/// Lower direct named children in execution order. Supply a validated block
/// where extras are inert. `None` from the classifier stops before that site:
/// prefix events remain valid, but the caller must not apply end checks.
/// A return exits its own traversal, even inside nested branches. For the
/// distinction between a failed path and missing evidence use [`follow`].
pub fn walk<'tree, E>(
    body: &SyntaxNode<'tree>,
    classify: impl FnMut(&SyntaxNode<'tree>) -> Option<Step<'tree, E>>,
) -> (Vec<E>, Option<Span>) {
    let path = follow(body, classify);
    (path.events, path.stop.map(Stop::site))
}

/// Like [`walk`], preserving the reason the path stopped. Apply summaries
/// only after establishing dispatch, argument effects and continuation. The
/// caller bounds expansion and decides how a result affects control flow.
pub fn follow<'tree, E>(
    body: &SyntaxNode<'tree>,
    mut classify: impl FnMut(&SyntaxNode<'tree>) -> Option<Step<'tree, E>>,
) -> Path<E> {
    let mut events = Vec::new();
    let mut pending = Vec::new();
    schedule(&mut pending, body);
    while let Some(node) = pending.pop() {
        let range = node.range();
        match classify(&node) {
            Some(Step::Preserve) => (),
            Some(Step::Emit(event)) => events.push(event),
            Some(Step::Enter(inner))
                if std::ptr::eq(node.get_doc(), inner.get_doc())
                    && inner.range().start > range.start
                    && inner.range().end <= range.end =>
            {
                schedule(&mut pending, &inner);
            }
            Some(Step::Return) => break,
            Some(Step::Apply(path)) => {
                events.extend(path.events);
                if path.stop.is_some() {
                    return Path {
                        events,
                        stop: path.stop,
                    };
                }
            }
            Some(Step::Fail) => {
                return Path {
                    events,
                    stop: Some(Stop::Failed(Span::new(range.start, range.end))),
                }
            }
            Some(Step::Enter(_)) | None => {
                return Path {
                    events,
                    stop: Some(Stop::Unknown(Span::new(range.start, range.end))),
                }
            }
        }
    }
    Path { events, stop: None }
}

fn schedule<'a>(pending: &mut Vec<SyntaxNode<'a>>, block: &SyntaxNode<'a>) {
    let start = pending.len();
    pending.extend(block.named_children().filter(|n| !n.is_extra()));
    pending[start..].reverse();
}
