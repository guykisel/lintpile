//! Normal arrivals at a direct statement in a Rust block. The caller supplies
//! effects, including any trusted diverging macros, for a closed syntax subset.
//! No inference of call targets, correlated conditions, unwinding or cleanup.
use ast_grep_language::SupportLang;
use lintpile_core::{
    graph::{ConditionalGraph, Edge, Guard},
    Inventory, Location, Span,
};

use crate::SyntaxNode;

/// For a branch, classify each result separately. A statement is the expression
/// without its semicolon, or a declaration. Return `None` for unsupported syntax.
pub enum Site<'tree> {
    Branch(SyntaxNode<'tree>, bool),
    Statement(SyntaxNode<'tree>),
}

pub enum Action<K> {
    Next(K),
    Stop,
}

pub struct Prefix<K> {
    pub graph: ConditionalGraph<usize, K, ()>,
    pub entry: usize,
    pub before: usize,
}

struct Builder<'a, F, K> {
    path: &'a str,
    classify: F,
    edges: Vec<Edge<usize, K, ()>>,
    count: usize,
}

/// Lower the preceding siblings, not the statement itself or any outer scope.
/// Supports `if` with optional block `else`. The classifier must account for
/// the entire effect of each other statement and condition on normal completion.
/// A bypass is a syntactic path unless the caller also establishes feasibility.
pub fn before<'tree, K: Ord>(
    statement: &SyntaxNode<'tree>,
    path: &str,
    classify: impl Fn(Site<'tree>) -> Option<Action<K>>,
) -> Option<Prefix<K>> {
    let block = statement.parent()?;
    if statement.lang() != &SupportLang::Rust
        || block.kind() != "block"
        || !statement.is_named()
        || statement.is_extra()
        || crate::node_has_error(&block)
    {
        return None;
    }
    let mut builder = Builder {
        path,
        classify,
        edges: Vec::new(),
        count: 0,
    };
    let before = 0;
    let entry = builder.block(&block, statement.range().start, before, 0)?;
    Some(Prefix {
        graph: ConditionalGraph::new(Inventory::Complete, builder.edges),
        entry,
        before,
    })
}

impl<'tree, K, F: Fn(Site<'tree>) -> Option<Action<K>>> Builder<'_, F, K> {
    fn connect(&mut self, from: usize, to: usize, site: Site<'tree>) -> Option<()> {
        let range = match &site {
            Site::Branch(node, _) | Site::Statement(node) => node.range(),
        };
        if let Action::Next(kind) = (self.classify)(site)? {
            self.edges.push(Edge {
                from,
                to,
                kind,
                guard: Guard::Always,
                site: Location::file(self.path).with_span(Span::new(range.start, range.end), None),
            });
        }
        Some(())
    }

    // Build backwards: both arms continue at the same already-built suffix.
    fn block(
        &mut self,
        block: &SyntaxNode<'tree>,
        end: usize,
        mut next: usize,
        depth: usize,
    ) -> Option<usize> {
        if depth > 32 || block.kind() != "block" {
            return None;
        }
        let statements: Vec<_> = block
            .named_children()
            .filter(|n| !n.is_extra() && n.range().start < end)
            .collect();
        for statement in statements.into_iter().rev() {
            let node = if statement.kind() == "expression_statement" {
                statement.named_children().find(|n| !n.is_extra())?
            } else {
                statement
            };
            self.count += 1;
            let point = self.count;
            if node.kind() == "if_expression" {
                let condition = node.field("condition")?;
                let yes = self.block(&node.field("consequence")?, end, next, depth + 1)?;
                let no = if let Some(other) = node.field("alternative") {
                    let body = other.named_children().find(|n| !n.is_extra())?;
                    self.block(&body, end, next, depth + 1)?
                } else {
                    next
                };
                self.connect(point, yes, Site::Branch(condition.clone(), true))?;
                self.connect(point, no, Site::Branch(condition, false))?;
            } else {
                self.connect(point, next, Site::Statement(node))?;
            }
            next = point;
        }
        Some(next)
    }
}
