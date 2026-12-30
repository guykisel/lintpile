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
}

/// Lower direct named children in execution order. Supply a validated block
/// where extras are inert. `None` from the classifier stops before that site:
/// prefix events remain valid, but the caller must not apply end checks.
/// A return exits the entire traversal, even inside nested branches.
pub fn walk<'tree, E>(
    body: &SyntaxNode<'tree>,
    mut classify: impl FnMut(&SyntaxNode<'tree>) -> Option<Step<'tree, E>>,
) -> (Vec<E>, Option<Span>) {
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
            Some(Step::Enter(_)) | None => {
                return (events, Some(Span::new(range.start, range.end)))
            }
        }
    }
    (events, None)
}

fn schedule<'a>(pending: &mut Vec<SyntaxNode<'a>>, block: &SyntaxNode<'a>) {
    let start = pending.len();
    pending.extend(block.named_children().filter(|n| !n.is_extra()));
    pending[start..].reverse();
}
