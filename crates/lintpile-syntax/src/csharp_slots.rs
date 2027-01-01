//! Project straight-line C# array stores onto one owner slot or one field.
//! Syntax supplies the access path; the project supplies the API contract.

use crate::{csharp_reads::argument, SyntaxNode};
use ast_grep_language::SupportLang;
use lintpile_core::{
    writeback::{observe, Access, Step, TransferMode, Value},
    Inventory, Span,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Getter {
    /// A fresh, unretained shallow copy on each read. Any setter copies in.
    Snapshot,
    /// A stable, writable view of owner storage. No setter modeled.
    Live,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elements {
    Inline,
    References,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contract {
    pub getter: Getter,
    pub elements: Elements,
}

/// Original nodes for checking the receiver, accessor and mutation contract.
/// The method uses one named receiver, array member, index and projection.
pub struct Path<'t> {
    pub parameter: SyntaxNode<'t>,
    pub member: SyntaxNode<'t>,
    pub index: SyntaxNode<'t>,
    /// None for slot replacement, including replacement of a reference.
    pub field: Option<SyntaxNode<'t>>,
    /// Every whole-array assignment that must be a verified copy-in.
    pub setters: Vec<Span>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    Owner,
    Snapshot,
    Referent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Store {
    pub expression: Span,
    pub getter: Span,
    /// The store directly indexes a getter result, not a local array.
    pub direct: bool,
    pub destination: Destination,
    /// Does this store reach the final read of the projected owner state?
    /// A later replacement can supersede even a direct owner write.
    pub reaches: bool,
}

pub struct Report<'t> {
    pub path: Path<'t>,
    pub contract: Contract,
    pub stores: Vec<Store>,
}

const NODE_LIMIT: usize = 4096;

fn span(n: &SyntaxNode<'_>) -> Span {
    let r = n.range();
    Span::new(r.start, r.end)
}

fn parts<'t>(node: &SyntaxNode<'t>) -> Vec<SyntaxNode<'t>> {
    node.children()
        .filter(|c| c.is_named() && c.kind() != "comment")
        .collect()
}

fn ungroup(mut n: SyntaxNode<'_>) -> Option<SyntaxNode<'_>> {
    while n.kind() == "parenthesized_expression" {
        let [child]: [_; 1] = parts(&n).try_into().ok()?;
        n = child;
    }
    Some(n)
}

fn id(n: &SyntaxNode<'_>) -> Option<String> {
    let name = n.text();
    (n.kind() == "identifier" && name.is_ascii() && !name.contains(['@', '\\']))
        .then(|| name.into_owned())
}

fn member<'t>(n: &SyntaxNode<'t>) -> Option<(SyntaxNode<'t>, SyntaxNode<'t>)> {
    if n.kind() != "member_access_expression" || !n.children().any(|c| c.kind() == ".") {
        return None;
    }
    Some((ungroup(n.field("expression")?)?, n.field("name")?))
}

enum Action {
    Get(Span),
    Set(Span),
    Store {
        getter: Span,
        expression: Span,
        direct: bool,
    },
}

#[derive(Default)]
struct Plan<'t> {
    parameters: BTreeMap<String, SyntaxNode<'t>>,
    locals: BTreeMap<String, Span>,
    property: Option<(String, SyntaxNode<'t>)>,
    projection: Option<(SyntaxNode<'t>, Option<SyntaxNode<'t>>)>,
    setters: Vec<Span>,
    actions: Vec<Action>,
}

impl<'t> Plan<'t> {
    fn property(&mut self, n: &SyntaxNode<'t>) -> Option<()> {
        let (base, name) = member(n)?;
        let receiver = id(&base)?;
        self.parameters.get(&receiver)?;
        let key = id(&name)?;
        let (previous, property) = self
            .property
            .get_or_insert_with(|| (receiver.clone(), name));
        (*previous == receiver && property.text() == key).then_some(())
    }

    fn array(&mut self, n: &SyntaxNode<'t>) -> Option<Span> {
        if n.kind() == "identifier" {
            return self.locals.get(&id(n)?).copied();
        }
        self.property(n)?;
        let site = span(n);
        self.actions.push(Action::Get(site));
        Some(site)
    }

    fn local(&mut self, n: &SyntaxNode<'t>) -> Option<()> {
        let [decl]: [_; 1] = parts(n).try_into().ok()?;
        let [ty, binding]: [_; 2] = parts(&decl).try_into().ok()?;
        if decl.kind() != "variable_declaration"
            || ty.kind() != "implicit_type"
            || binding.kind() != "variable_declarator"
        {
            return None;
        }
        let [name, value]: [_; 2] = parts(&binding).try_into().ok()?;
        let key = id(&name)?;
        let source = self.array(&ungroup(value)?)?;
        if self.parameters.contains_key(&key) || self.locals.insert(key, source).is_some() {
            return None;
        }
        Some(())
    }

    fn input(&self, n: &SyntaxNode<'_>) -> bool {
        n.kind() == "integer_literal" || id(n).is_some_and(|key| self.parameters.contains_key(&key))
    }

    fn replacement(&self, n: &SyntaxNode<'_>) -> bool {
        if self.input(n) {
            return true;
        }
        // Also admit new Item { hp = 2 } under the independent RHS contract.
        let children = parts(n);
        let [ty, init] = children.as_slice() else {
            return false;
        };
        if n.kind() != "object_creation_expression"
            || id(ty).is_none()
            || init.kind() != "initializer_expression"
        {
            return false;
        }
        parts(init).iter().all(|assign| {
            assign.kind() == "assignment_expression"
                && assign.children().any(|c| c.kind() == "=")
                && assign.field("left").is_some_and(|key| id(&key).is_some())
                && assign
                    .field("right")
                    .is_some_and(|value| self.input(&value))
        })
    }

    fn statement(&mut self, n: &SyntaxNode<'t>) -> Option<()> {
        if n.kind() == "local_declaration_statement" {
            return self.local(n);
        }
        if n.kind() != "expression_statement" {
            return None;
        }
        let [expr]: [_; 1] = parts(n).try_into().ok()?;
        let left = match expr.kind().as_ref() {
            "assignment_expression" if expr.children().any(|c| c.kind() == "=") => {
                let lhs = ungroup(expr.field("left")?)?;
                let rhs = ungroup(expr.field("right")?)?;
                if let Some(source) = id(&rhs).and_then(|key| self.locals.get(&key).copied()) {
                    self.property(&lhs)?;
                    self.setters.push(span(&expr));
                    self.actions.push(Action::Set(source));
                    return Some(());
                }
                if !self.replacement(&rhs) {
                    return None;
                }
                lhs
            }
            "postfix_unary_expression" | "prefix_unary_expression"
                if self.projection.is_none()
                    && expr
                        .children()
                        .any(|c| matches!(c.kind().as_ref(), "++" | "--")) =>
            {
                let [operand]: [_; 1] = parts(&expr).try_into().ok()?;
                ungroup(operand)?
            }
            _ => return None,
        };
        let (element, field) = if let Some((base, name)) = member(&left) {
            id(&name)?;
            (base, Some(name))
        } else {
            (left, None)
        };
        if element.kind() != "element_access_expression" {
            return None;
        }
        let args = element.field("subscript")?;
        if parts(&args).len() != 1 {
            return None;
        }
        let index = ungroup(argument(&args, 0)?)?;
        if !self.input(&index) {
            return None;
        }
        if let Some((first, prior)) = &self.projection {
            if first.text() != index.text()
                || prior.as_ref().map(SyntaxNode::text) != field.as_ref().map(SyntaxNode::text)
            {
                return None;
            }
        } else {
            self.projection = Some((index, field));
        }
        let array = ungroup(element.field("expression")?)?;
        let getter = self.array(&array)?;
        self.actions.push(Action::Store {
            getter,
            expression: span(&expr),
            direct: array.kind() != "identifier",
        });
        Some(())
    }
}

/// Analyze one block-bodied method from an unrecovered C# tree. Supply a
/// verified contract for this exact path and target, not a spelling match.
/// Require ordinary arrays, stable indices, independent RHS values, no hidden
/// mutations, conversions or escapes, and normal completion. Return `None`
/// for missing evidence, including ref returns and proxy setters.
///
/// Recognizes `var` aliases, one-dimensional indexed stores, one field on
/// the element, initial ++/-- and explicit copy-in from a named array. Reject
/// unsupported methods as a whole; `None` never means verified absence.
/// The method budget is 4096 syntax nodes including punctuation.
pub fn analyze<'t>(
    method: &SyntaxNode<'t>,
    resolve: impl FnOnce(&Path<'t>) -> Option<Contract>,
) -> Option<Report<'t>> {
    if *method.lang() != SupportLang::CSharp
        || method.kind() != "method_declaration"
        || method.root().root().get_inner_node().has_error()
        || method.ancestors().any(|p| p.kind().starts_with("preproc_"))
    {
        return None;
    }
    let body = method.field("body")?;
    if body.kind() != "block"
        || method
            .dfs()
            .enumerate()
            .any(|(i, n)| i >= NODE_LIMIT || n.kind().starts_with("preproc_"))
    {
        return None;
    }
    let mut plan = Plan::default();
    for parameter in parts(&method.field("parameters")?) {
        if parameter.kind() != "parameter" || parameter.children().any(|p| p.kind() == "modifier") {
            return None;
        }
        let name = id(&parameter.field("name")?)?;
        if plan.parameters.insert(name, parameter).is_some() {
            return None;
        }
    }
    for statement in parts(&body) {
        plan.statement(&statement)?;
    }
    let (owner, member) = plan.property?;
    let (index, field) = plan.projection?;
    let path = Path {
        parameter: plan.parameters.remove(&owner)?,
        member,
        index,
        field,
        setters: plan.setters,
    };
    let contract = resolve(&path)?;
    if contract.getter == Getter::Live && !path.setters.is_empty() {
        return None;
    }
    let through_link = path.field.is_some() && contract.elements == Elements::References;
    let stores = trace(&plan.actions, contract.getter, through_link)?;
    Some(Report {
        path,
        contract,
        stores,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Owner,
    Item,
    Array(usize),
    Target(usize),
}

fn trace(actions: &[Action], getter: Getter, through_link: bool) -> Option<Vec<Store>> {
    use Key::{Array, Item, Owner, Target};
    let mut steps = Vec::new();
    let value = if through_link {
        steps.push((Step::Root(Item, Value::Plain), None));
        Value::Link(Item)
    } else {
        Value::Plain
    };
    steps.push((Step::Root(Owner, value), None));
    for action in actions {
        let step = match *action {
            Action::Get(site) => Step::Bind {
                from: Owner,
                into: Array(site.start),
                access: match getter {
                    Getter::Snapshot => Access::ContainerCopy,
                    Getter::Live => Access::Borrow,
                },
            },
            Action::Set(source) => Step::Transfer {
                from: Array(source.start),
                to: Owner,
                mode: TransferMode::Replace,
            },
            Action::Store {
                getter: site,
                expression,
                ..
            } => {
                let mut to = Array(site.start);
                if through_link {
                    let target = Target(expression.start);
                    steps.push((
                        Step::Bind {
                            from: to,
                            into: target,
                            access: Access::Dereference,
                        },
                        None,
                    ));
                    to = target;
                }
                Step::Write(to, Value::Plain)
            }
        };
        steps.push((step, Some(action)));
    }
    let read = if through_link { Item } else { Owner };
    // At most two roots and two steps per action.
    let observed = observe(&steps, read, Inventory::Complete, 2 + 2 * NODE_LIMIT).ok()?;
    let mut stores = Vec::new();
    for event in observed.events {
        if let Some(Action::Store {
            getter,
            expression,
            direct,
        }) = *event.site
        {
            let destination = match event.storage {
                Owner => Destination::Owner,
                Item => Destination::Referent,
                Array(_) => Destination::Snapshot,
                Target(_) => return None,
            };
            stores.push(Store {
                expression: *expression,
                getter: *getter,
                direct: *direct,
                destination,
                reaches: event.contributes,
            });
        }
    }
    Some(stores)
}
