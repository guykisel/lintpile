//! Normal control flow of one resolved C++ function body. The caller supplies
//! effect contracts, including automatic object lifetimes. No implicit exception
//! paths, target resolution, preprocessing or diagnostic policy.

use std::collections::BTreeMap;

use crate::SyntaxNode;
use ast_grep_language::SupportLang;
use lintpile_core::{
    exits::{Effect, Exit, Node, Operand},
    Span,
};

/// An automatic object's destructor uses its declaration span. Distinguish it
/// from initialization at the same site. Fallthrough uses the closing brace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub span: Span,
    pub cleanup: bool,
}

impl Site {
    fn at(node: &SyntaxNode<'_>) -> Self {
        let range = node.range();
        Self {
            span: Span::new(range.start, range.end),
            cleanup: false,
        }
    }
}

/// All modeled effects in evaluation order, including those of helpers.
/// Only declarations may register cleanup. Empty lists assert no effects.
pub struct Actions<K, V> {
    pub now: Vec<Effect<K, V>>,
    pub cleanup: Vec<Effect<K, V>>,
}

/// Classify entire sites in one closed context, not merely their spellings.
/// Supply resolved storage IDs, fresh acquisition identities and side-effect-free
/// tests and return operands. Return `None` for unknown calls, lifetimes or
/// possible escapes. Classifiers are queries, not called in execution order.
pub trait Contracts<'tree, F, K, V> {
    /// An immutable decision and its value on the true arm. Distinct IDs
    /// must vary independently. Account for negation in the supplied value.
    fn condition(&self, value: &SyntaxNode<'tree>) -> Option<(F, bool)>;
    /// A whole declaration or expression statement, including its semicolon.
    fn actions(&self, statement: &SyntaxNode<'tree>) -> Option<Actions<K, V>>;
    /// A by-value result, captured before any enclosing cleanup runs.
    fn result(&self, expression: &SyntaxNode<'tree>) -> Option<Operand<K, V>>;
}

pub struct Flow<F, K, V> {
    pub entry: usize,
    pub nodes: Vec<Node<F, K, V, Site>>,
    // An immutable flag may occur more than once, even with opposite polarity.
    tests: BTreeMap<usize, (Span, bool)>,
}

impl<F: Ord, K, V> Flow<F, K, V> {
    /// Written conditions in execution order, with the observed truth of
    /// each expression (not the underlying flag). Use an exit from this flow.
    pub fn decisions<'a>(
        &'a self,
        exit: &'a Exit<F, K, V, Site>,
    ) -> impl Iterator<Item = (Span, bool)> + 'a {
        exit.path.iter().filter_map(|&id| {
            let &(span, positive) = self.tests.get(&id)?;
            let Node::Test { flag, .. } = self.nodes.get(id)? else {
                return None;
            };
            Some((span, *exit.choices.get(flag)? == positive))
        })
    }
}

const MAX_NODES: usize = 4096;
const MAX_DEPTH: usize = 32;

/// Lower one top-level definition from the caller's parsed C++ snapshot.
/// Supply a valid function with no hidden transfers of control or unmodeled
/// parameter cleanup. An unsupported site blocks only paths that reach it.
/// Reject malformed syntax, preprocessing directives and construction beyond
/// 32 nested scopes, 4096 syntax nodes or 4096 output nodes.
/// Pass `nodes` and `entry` to `lintpile_core::exits::analyze` with a separate
/// visit budget. Only completed paths are witnesses; inspect `first_gap` too.
pub fn lower<'tree, F, K: Copy, V: Copy>(
    function: &SyntaxNode<'tree>,
    contracts: &impl Contracts<'tree, F, K, V>,
) -> Option<Flow<F, K, V>> {
    if function.lang() != &SupportLang::Cpp
        || function.kind() != "function_definition"
        || function.parent()?.kind() != "translation_unit"
    {
        return None;
    }
    let body = function.field("body")?;
    if body.kind() != "compound_statement"
        || function.get_inner_node().has_error()
        || function.dfs().take(MAX_NODES + 1).count() > MAX_NODES
        || function.dfs().any(|n| n.kind().starts_with("preproc_"))
    {
        return None;
    }
    let close = body.range().end;
    let at = Site {
        span: Span::new(close - 1, close),
        cleanup: false,
    };
    let mut flow = Flow {
        entry: 0,
        nodes: vec![Node::End { at }],
        tests: BTreeMap::new(),
    };
    flow.entry = flow.scope(&body, 0, 0, MAX_DEPTH, contracts)?;
    Some(flow)
}

// Resolve lifetime boundaries in source order; wire the continuation backwards.
// Each statement sees only the objects already constructed at that point.
enum Pending<'tree, K, V> {
    Write(Site, Vec<Effect<K, V>>),
    Control(SyntaxNode<'tree>, usize),
    Unknown(Site),
}

impl<F, K: Copy, V: Copy> Flow<F, K, V> {
    fn push(&mut self, node: Node<F, K, V, Site>) -> Option<usize> {
        if self.nodes.len() >= MAX_NODES {
            return None;
        }
        self.nodes.push(node);
        Some(self.nodes.len() - 1)
    }

    fn prepend(&mut self, effects: &[Effect<K, V>], at: Site, mut next: usize) -> Option<usize> {
        for &effect in effects.iter().rev() {
            match effect {
                Effect::Set { .. } | Effect::Acquire(_) | Effect::Release(_) => {
                    next = self.push(Node::Apply { effect, at, next })?;
                }
                Effect::Return(_) | Effect::Throw => return None,
            }
        }
        Some(next)
    }

    fn scope<'tree>(
        &mut self,
        body: &SyntaxNode<'tree>,
        mut normal: usize,
        mut leave: usize,
        depth: usize,
        contracts: &impl Contracts<'tree, F, K, V>,
    ) -> Option<usize> {
        let depth = depth.checked_sub(1)?;
        let statements: Vec<_> = if body.kind() == "compound_statement" {
            body.named_children().filter(|s| !s.is_extra()).collect()
        } else {
            vec![body.clone()]
        };
        let mut pending = Vec::new();
        // Bound retained helper expansions before wiring this scope backwards.
        let mut remaining = MAX_NODES - self.nodes.len();
        for stmt in statements {
            let at = Site::at(&stmt);
            if !matches!(stmt.kind().as_ref(), "declaration" | "expression_statement") {
                pending.push(Pending::Control(stmt, leave));
                continue;
            }
            let Some(Actions { now, cleanup }) = contracts.actions(&stmt) else {
                pending.push(Pending::Unknown(at));
                continue;
            };
            remaining = remaining.checked_sub(now.len())?;
            if !cleanup.is_empty() {
                if stmt.kind() != "declaration" {
                    return None;
                }
                let destructor = Site {
                    cleanup: true,
                    ..at
                };
                let after = self.prepend(&cleanup, destructor, normal)?;
                leave = if normal == leave {
                    after
                } else {
                    self.prepend(&cleanup, destructor, leave)?
                };
                normal = after;
            }
            pending.push(Pending::Write(at, now));
        }
        for item in pending.into_iter().rev() {
            normal = match item {
                Pending::Write(at, ops) => self.prepend(&ops, at, normal)?,
                Pending::Unknown(at) => self.push(Node::Opaque { at })?,
                Pending::Control(stmt, exit) => {
                    self.control(&stmt, normal, exit, depth, contracts)?
                }
            };
        }
        Some(normal)
    }

    fn control<'tree>(
        &mut self,
        stmt: &SyntaxNode<'tree>,
        normal: usize,
        leave: usize,
        depth: usize,
        contracts: &impl Contracts<'tree, F, K, V>,
    ) -> Option<usize> {
        let at = Site::at(stmt);
        match stmt.kind().as_ref() {
            "compound_statement" => self.scope(stmt, normal, leave, depth, contracts),
            "return_statement" => {
                let value = stmt.named_children().find(|n| !n.is_extra());
                let payload = if let Some(expr) = value {
                    let Some(operand) = contracts.result(&expr) else {
                        return self.push(Node::Opaque { at });
                    };
                    Some(operand)
                } else {
                    None
                };
                self.push(Node::Apply {
                    effect: Effect::Return(payload),
                    at,
                    next: leave,
                })
            }
            "if_statement" => {
                let condition = stmt.field("condition")?;
                if condition.field("initializer").is_some()
                    || stmt.children().any(|n| n.kind() == "constexpr")
                {
                    return self.push(Node::Opaque { at });
                }
                let expr = condition.field("value")?;
                if expr.kind() == "declaration" {
                    return self.push(Node::Opaque { at });
                }
                let Some((flag, positive)) = contracts.condition(&expr) else {
                    return self.push(Node::Opaque { at });
                };
                let yes =
                    self.scope(&stmt.field("consequence")?, normal, leave, depth, contracts)?;
                let no = if let Some(other) = stmt.field("alternative") {
                    let arm = other.named_children().find(|n| !n.is_extra())?;
                    self.scope(&arm, normal, leave, depth, contracts)?
                } else {
                    normal
                };
                let (yes, no) = if positive { (yes, no) } else { (no, yes) };
                let id = self.push(Node::Test { flag, yes, no })?;
                self.tests.insert(id, (Site::at(&expr).span, positive));
                Some(id)
            }
            _ => self.push(Node::Opaque { at }),
        }
    }
}
