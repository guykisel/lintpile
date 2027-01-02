//! Two views of a single written Rust `impl`. This is not type resolution,
//! expansion, or proof that a condition executes. Do not pool configurations.
use lintpile_core::{Inventory, Span};
use lintpile_resolution::footprint::{self, Difference, Footprint};
use std::collections::BTreeMap;
use tree_sitter::Node;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Member<'a> {
    Field(&'a str),
    /// A declaration or direct `self.method()` call, keyed by spelling.
    Method(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Atom<'a> {
    Field(&'a str),
    Test { field: &'a str, method: &'a str },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Term<'a> {
    Positive(Atom<'a>),
    Negated(Atom<'a>),
}

pub struct Methods<'a> {
    uses: BTreeMap<&'a str, Footprint<Member<'a>, Span>>,
    guards: BTreeMap<&'a str, Footprint<Term<'a>, Span>>,
}

impl<'a> Methods<'a> {
    /// Pass the original source for this tree. Include direct functions only;
    /// reject duplicate names and unknown members instead of merging bodies.
    pub fn collect(item: Node<'_>, source: &'a str) -> Option<Self> {
        if item.kind() != "impl_item" || item.has_error() {
            return None;
        }
        let mut uses = BTreeMap::new();
        let mut guards = BTreeMap::new();
        let body = item.child_by_field_name("body")?;
        let mut cursor = body.walk();
        for member in body.named_children(&mut cursor).filter(|n| !n.is_extra()) {
            match member.kind() {
                "attribute_item" | "inner_attribute_item" | "const_item" | "type_item" => continue,
                "function_item" => {}
                _ => return None,
            }
            let declaration = member.child_by_field_name("name")?;
            let name = identifier(declaration, source)?;
            let block = member.child_by_field_name("body")?;
            let mut facts = member_uses(block, source);
            facts.record(Member::Method(name), Span::from(declaration.byte_range()));
            if uses.insert(name, facts).is_some() {
                return None;
            }
            if member
                .child_by_field_name("return_type")
                .is_some_and(|ty| source.get(ty.byte_range()) == Some("bool"))
                && let Some(terms) = guard(block, source)
            {
                guards.insert(name, terms);
            }
        }
        Some(Self { uses, guards })
    }

    /// Select fields, method names or both. No inference of helper effects.
    pub fn groups(&self, include: impl Fn(Member<'a>) -> bool) -> Option<Vec<Vec<&'a str>>> {
        footprint::groups(&self.uses, Inventory::Complete, |key| include(*key))
    }

    pub fn uses(&self, method: &str) -> Option<&Footprint<Member<'a>, Span>> {
        self.uses.get(method)
    }

    /// Compare the same guard across two snapshots with `Footprint::difference`.
    pub fn guard(&self, method: &str) -> Option<&Footprint<Term<'a>, Span>> {
        self.guards.get(method)
    }

    /// Compare signed terms of two simple conjunctions. This ignores order
    /// and multiplicity; even an empty difference is not program equivalence.
    pub fn compare(&self, left: &str, right: &str) -> Option<Difference<'_, Term<'a>, Span>> {
        self.guard(left)?.difference(self.guard(right)?)
    }
}

fn only(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    let mut nodes = node.named_children(&mut cursor).filter(|n| !n.is_extra());
    let first = nodes.next()?;
    nodes.next().is_none().then_some(first)
}

fn identifier<'a>(node: Node<'_>, source: &'a str) -> Option<&'a str> {
    let text = source.get(node.byte_range())?;
    Some(text.strip_prefix("r#").unwrap_or(text))
}

fn field(node: Node<'_>) -> Option<Node<'_>> {
    if node.kind() != "field_expression" || node.child_by_field_name("value")?.kind() != "self" {
        return None;
    }
    node.child_by_field_name("field")
}

fn member_uses<'a>(body: Node<'_>, source: &'a str) -> Footprint<Member<'a>, Span> {
    let mut uses = Footprint::new(Inventory::Complete);
    let mut pending = vec![body];
    let mut cursor = body.walk();
    while let Some(node) = pending.pop() {
        match node.kind() {
            "function_item" | "impl_item" | "mod_item" | "trait_item" => continue,
            "macro_invocation" => {
                uses.inventory = Inventory::Partial;
                continue;
            }
            _ => {}
        }
        // self.log() names a method; self.log.write() uses the log field.
        if let Some(id) = field(node) {
            let Some(key) = identifier(id, source) else {
                uses.inventory = Inventory::Partial;
                continue;
            };
            let callee = node
                .parent()
                .is_some_and(|p| p.child_by_field_name("function") == Some(node));
            uses.record(
                if callee {
                    Member::Method(key)
                } else {
                    Member::Field(key)
                },
                Span::from(id.byte_range()),
            );
        }
        pending.extend(node.named_children(&mut cursor).filter(|n| !n.is_extra()));
    }
    uses
}

fn atom<'a>(node: Node<'_>, source: &'a str) -> Option<Atom<'a>> {
    if node.kind() != "call_expression" {
        return Some(Atom::Field(identifier(field(node)?, source)?));
    }
    let args = node.child_by_field_name("arguments")?;
    let mut cursor = args.walk();
    if args.named_children(&mut cursor).any(|n| !n.is_extra()) {
        return None;
    }
    let callee = node.child_by_field_name("function")?;
    if callee.kind() != "field_expression" {
        return None;
    }
    Some(Atom::Test {
        field: identifier(field(callee.child_by_field_name("value")?)?, source)?,
        method: identifier(callee.child_by_field_name("field")?, source)?,
    })
}

fn guard<'a>(body: Node<'_>, source: &'a str) -> Option<Footprint<Term<'a>, Span>> {
    let mut terms = Footprint::new(Inventory::Complete);
    let mut pending = vec![only(body)?];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "parenthesized_expression" => pending.push(only(node)?),
            "binary_expression" if node.child_by_field_name("operator")?.kind() == "&&" => {
                pending.push(node.child_by_field_name("right")?);
                pending.push(node.child_by_field_name("left")?);
            }
            "unary_expression" if node.child(0)?.kind() == "!" => {
                let mut operand = only(node)?;
                while operand.kind() == "parenthesized_expression" {
                    operand = only(operand)?;
                }
                terms.record(
                    Term::Negated(atom(operand, source)?),
                    node.byte_range().into(),
                );
            }
            _ => terms.record(
                Term::Positive(atom(node, source)?),
                node.byte_range().into(),
            ),
        }
    }
    Some(terms)
}
