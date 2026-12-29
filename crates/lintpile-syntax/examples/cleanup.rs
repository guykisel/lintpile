//! C# method body in a closed synthetic contract. `Tint` enters blue (1);
//! `saved`, `inner` and `h` are scalar locals. The only decisions are
//! immutable Boolean inputs. Only the explicit throw can throw. No ambient
//! ownership: AcquireA/B create identities 7/8 once. Returning a live target
//! transfers it. This is not a contract for arbitrary C# with similar names.

use std::collections::BTreeMap;

use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{
    exits::{
        analyze, Effect, Exit, Node,
        Operand::{Load, Value},
        Outcome, Report,
    },
    Span,
};
use tree_sitter::Node as Syntax;

pub type Completion<'a> = Exit<&'a str, &'static str, u8, Span>;
type Step<'a> = Node<&'a str, &'static str, u8, Span>;
const BLUE: u8 = 1;

pub struct Body<'a> {
    source: &'a str,
    pub nodes: Vec<Step<'a>>,
    entry: usize,
    remaining: usize,
}

impl<'a> Body<'a> {
    pub fn paths(&self) -> Report<&'a str, &'static str, u8, Span> {
        analyze(
            &self.nodes,
            self.entry,
            &BTreeMap::from([("Tint", BLUE)]),
            4096,
        )
    }

    fn push(&mut self, node: Step<'a>) -> usize {
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    fn text(&self, node: Syntax<'_>) -> &'a str {
        &self.source[node.byte_range()]
    }

    // Only whole-value assignments within the fixed, resolved set of slots.
    fn assignment(&self, expr: Syntax<'_>) -> Option<Effect<&'static str, u8>> {
        if expr.kind() != "assignment_expression"
            || self.text(expr.child_by_field_name("operator")?) != "="
        {
            return None;
        }
        let left = self.text(expr.child_by_field_name("left")?);
        let right = self.text(expr.child_by_field_name("right")?);
        let slot = |name: &str| {
            ["Tint", "saved", "inner", "h"]
                .into_iter()
                .find(|&key| key == name)
        };
        let to = slot(left)?;
        let from = match right {
            "2" => Value(2),
            "3" => Value(3),
            "0" => Value(0),
            "7" => Value(7),
            _ => Load(slot(right)?),
        };
        Some(Effect::Set { to, from })
    }

    // Build backwards. A normal continuation includes later statements;
    // an abrupt one skips those but still enters every enclosing cleanup.
    fn lower(
        &mut self,
        stmt: Syntax<'_>,
        normal: usize,
        abrupt: usize,
        depth: usize,
    ) -> Option<usize> {
        self.remaining = self.remaining.checked_sub(1)?;
        let depth = depth.checked_sub(1)?;
        let at = Span::new(stmt.start_byte(), stmt.end_byte());
        match stmt.kind() {
            "block" => {
                let mut next = normal;
                for i in (0..stmt.named_child_count()).rev() {
                    next = self.lower(
                        stmt.named_child(u32::try_from(i).ok()?)?,
                        next,
                        abrupt,
                        depth,
                    )?;
                }
                Some(next)
            }
            "if_statement" => {
                let flag = self.text(stmt.child_by_field_name("condition")?);
                if !matches!(
                    flag,
                    "failed" | "early" | "give" | "restore" | "release" | "clear" | "cancel"
                ) {
                    return None;
                }
                let yes = self.lower(
                    stmt.child_by_field_name("consequence")?,
                    normal,
                    abrupt,
                    depth,
                )?;
                let no = match stmt.child_by_field_name("alternative") {
                    Some(other) => self.lower(other, normal, abrupt, depth)?,
                    None => normal,
                };
                Some(self.push(Node::Test { flag, yes, no }))
            }
            "try_statement" if stmt.named_child_count() == 2 => {
                let clause = stmt.named_child(1)?;
                if clause.kind() != "finally_clause" {
                    return None;
                }
                let cleanup = clause.named_child(0)?;
                let on_exit = self.lower(cleanup, abrupt, abrupt, depth)?;
                let on_success = if normal == abrupt {
                    on_exit
                } else {
                    self.lower(cleanup, normal, abrupt, depth)?
                };
                self.lower(
                    stmt.child_by_field_name("body")?,
                    on_success,
                    on_exit,
                    depth,
                )
            }
            // Exact call and exit contracts. A changed leaf is an evidence gap.
            _ => {
                use Effect::{Acquire, Release, Return, Throw};
                let effect = match self.text(stmt) {
                    "AcquireA();" => Acquire(7),
                    "AcquireB();" => Acquire(8),
                    "ReleaseA();" => Release(Value(7)),
                    "ReleaseB();" => Release(Value(8)),
                    "return h;" => Return(Some(Load("h"))),
                    "return 0;" => Return(Some(Value(0))),
                    "throw new OperationCanceledException();" => Throw,
                    _ if stmt.kind() == "expression_statement" => {
                        let Some(write) =
                            stmt.named_child(0).and_then(|expr| self.assignment(expr))
                        else {
                            return Some(self.push(Node::Opaque { at }));
                        };
                        write
                    }
                    _ => return Some(self.push(Node::Opaque { at })),
                };
                let next = if matches!(effect, Return(_) | Throw) {
                    abrupt
                } else {
                    normal
                };
                Some(self.push(Node::Apply { effect, at, next }))
            }
        }
    }
}

/// Accept one block from a valid method in this contract. Reject directives
/// and structural ambiguity before lowering; bound expansion of cleanups.
pub fn parse(source: &str) -> Option<Body<'_>> {
    if source.len() > 16384 || source.contains('#') {
        return None;
    }
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&SupportLang::CSharp.get_ts_language())
        .ok()?;
    let tree = parser.parse(source, None)?;
    let root = tree.root_node();
    if root.has_error() || root.named_child_count() != 1 {
        return None;
    }
    let statement = root.named_child(0)?;
    let block = statement.named_child(0)?;
    if statement.kind() != "global_statement" || block.kind() != "block" {
        return None;
    }
    let end = block.end_byte();
    let mut body = Body {
        source,
        nodes: vec![Node::End {
            at: Span::new(end - 1, end),
        }],
        entry: 0,
        remaining: 512,
    };
    body.entry = body.lower(block, 0, 0, 32)?;
    Some(body)
}

/// Preservation policy: compare the effective value, not just the last API name.
pub fn tint_change(exit: &Completion<'_>) -> Option<Span> {
    // Body::paths supplies Tint on every input.
    let &(value, at) = exit.value(&"Tint")?;
    if value == BLUE {
        None
    } else {
        at
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    Lost(Span),
    ReturnedAfterRelease(Span),
}

/// Ownership policy, independent of tint. The caller owns only an actually
/// delivered live handle. A stale delivery is not a leak.
pub fn ownership(exit: &Completion<'_>) -> BTreeMap<u8, Problem> {
    exit.handles
        .iter()
        .filter_map(|(&id, life)| {
            let delivered = exit.outcome == Outcome::Returned(Some(id));
            match (delivered, life.released) {
                (false, None) => Some((id, Problem::Lost(life.acquired))),
                (true, Some(at)) => Some((id, Problem::ReturnedAfterRelease(at))),
                _ => None,
            }
        })
        .collect()
}

#[allow(dead_code)]
fn main() -> Result<(), &'static str> {
    let source = "{ saved=Tint; AcquireA(); Tint=2;
        try { return 0; } finally {
            if (restore) Tint=saved; else Tint=3;
            if (release) ReleaseA();
        } }";
    let paths = parse(source).ok_or("unsupported body")?.paths();
    assert_eq!(paths.first_gap, None);
    for exit in paths.exits {
        println!(
            "{:?}: tint changed={}, ownership={:?}",
            exit.choices,
            tint_change(&exit).is_some(),
            ownership(&exit)
        );
    }
    Ok(())
}
