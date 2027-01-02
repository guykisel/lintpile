//! Guarded member calls on parameters and their simple `auto` aliases.
//! This is evidence about written C++ in one snapshot, not a compiler.

use std::collections::BTreeMap;

use lintpile_core::{Inventory, Span};
use tree_sitter::Node;

use crate::SyntaxNode;
use ast_grep_language::{LanguageExt, SupportLang};

fn argument(list: Node<'_>, index: usize) -> Option<Node<'_>> {
    list.named_children(&mut list.walk())
        .filter(|n| !n.is_extra())
        .nth(index)
}

fn strip_parentheses(mut node: Node<'_>) -> Option<Node<'_>> {
    while node.kind() == "parenthesized_expression" {
        node = argument(node, 0)?;
    }
    Some(node)
}

/// How the parameter was declared. Different reference or pointer parameters
/// can still designate the same runtime object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passing {
    Value,
    Reference,
    Pointer,
}

/// Access through the current binding, independent of which object it names.
/// For ordinary nonvolatile objects of the written class, not type aliases
/// that hide qualifiers, proxies or overloaded dereferencing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Qualification {
    Mutable,
    /// The `const` token on this binding or inherited through a reference.
    Const(Span),
    /// Includes pointers: the pointer and its pointee have separate qualifiers.
    Unknown,
}

/// A chain starting at a parameter with a simple written type name. Spans
/// identify names in this source only. `binding` is the visible declaration;
/// `storage` follows references and pointer copies but stops at a value copy.
/// This assumes ordinary objects, raw pointers and no hidden rebinding. It says
/// nothing about what a method writes through shared members or proxies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receiver<'s> {
    pub type_name: &'s str,
    pub passing: Passing,
    pub qualification: Qualification,
    pub parameter: Span,
    pub binding: Span,
    pub storage: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call<'s> {
    pub span: Span,
    pub receiver: Receiver<'s>,
    pub method: &'s str,
    /// Declaration of the single identifier argument, if present.
    pub argument: Option<Span>,
}

/// If the site executes, this earlier predicate had the indicated result
/// under ordinary Boolean semantics. Not an assertion that it is still true.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guard<'s> {
    pub predicate: Call<'s>,
    pub result: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Duration {
    Automatic,
    Static,
    ThreadLocal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site<'s> {
    pub call: Call<'s>,
    /// Destination of a local initialization, absent for standalone calls.
    pub initializes: Option<(Span, Duration)>,
    /// Necessary conditions, not a proof of reachability or execution.
    pub guards: Vec<Guard<'s>>,
}

#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub struct Calls<'s> {
    pub sites: Vec<Site<'s>>,
    pub inventory: Inventory,
}

/// Collect direct statement and initializer calls, in source order, in
/// top-level function definitions. Predicate calls appear on the sites they
/// guard. Completeness is relative to this syntax, not all runtime effects.
/// Unsupported statements discard their entire function, not other functions.
/// Supply the actual source of interest; no macro expansion or type lookup.
pub fn collect(source: &str) -> Calls<'_> {
    let mut parser = tree_sitter::Parser::new();
    if parser
        .set_language(&SupportLang::Cpp.get_ts_language())
        .is_err()
    {
        return partial();
    }
    let Some(tree) = parser.parse(source, None) else {
        return partial();
    };
    collect_tree(tree.root_node(), source)
}

/// Borrow a previously parsed C++ translation unit. A different grammar,
/// subtree or recovered parse is incomplete, not evidence of absence.
///
/// ```
/// use ast_grep_language::{LanguageExt, SupportLang};
/// use lintpile_syntax::cpp_receivers::from_root;
/// let tree = SupportLang::Cpp.ast_grep("void f(Writer& w){ auto copy = w; copy.Write(); }");
/// let facts = from_root(&tree.root());
/// let writer = facts.sites[0].call.receiver;
/// assert_ne!(writer.storage, writer.parameter);
/// ```
pub fn from_root<'s>(root: &SyntaxNode<'s>) -> Calls<'s> {
    if root.lang() != &SupportLang::Cpp || root.parent().is_some() {
        return partial();
    }
    collect_tree(root.get_inner_node(), &root.get_doc().src)
}

fn partial<'s>() -> Calls<'s> {
    Calls {
        sites: Vec::new(),
        inventory: Inventory::Partial,
    }
}

fn collect_tree<'s>(root: Node<'_>, source: &'s str) -> Calls<'s> {
    if root.kind() != "translation_unit" || root.has_error() {
        return partial();
    }
    let mut calls = partial();
    calls.inventory = Inventory::Complete;
    for item in root.named_children(&mut root.walk()) {
        match item.kind() {
            "function_definition" => {
                let mut walk = Walk::new(source);
                if walk.members(item).is_some() {
                    calls.sites.extend(walk.sites);
                } else {
                    calls.inventory = Inventory::Partial;
                }
            }
            "comment" | "preproc_include" => {}
            _ => calls.inventory = Inventory::Partial,
        }
    }
    calls
}

/// A simple file-scope definition. Parameter order comes from the
/// signature, not the order in which the body happens to use parameters.
pub struct Definition<'s> {
    pub name: &'s str,
    pub parameters: Vec<Receiver<'s>>,
    pub body: Body<'s>,
}

/// A direct wrapper is a distinct shape, not a member-call-free leaf.
pub enum Body<'s> {
    Members(Vec<Site<'s>>),
    Forward {
        callee: &'s str,
        arguments: Vec<Receiver<'s>>,
        span: Span,
    },
}

/// Inspect one top-level C++ definition. Besides the member-call subset,
/// accept a single bare call forwarding named parameters. The written name
/// does not establish a unique callee or a matching argument convention.
pub fn definition<'s>(node: &SyntaxNode<'s>) -> Option<Definition<'s>> {
    if node.lang() != &SupportLang::Cpp
        || node.kind() != "function_definition"
        || node.parent()?.kind() != "translation_unit"
    {
        return None;
    }
    let function = node.get_inner_node();
    if function.has_error() {
        return None;
    }
    let mut walk = Walk::new(&node.get_doc().src);
    let name = function
        .child_by_field_name("declarator")?
        .child_by_field_name("declarator")?;
    if name.kind() != "identifier" {
        return None;
    }
    let params = name.parent()?.child_by_field_name("parameters")?;
    if params
        .children(&mut params.walk())
        .any(|n| n.kind() == "...")
    {
        return None;
    }
    let parameters = walk.parameters(function)?;
    let block = function.child_by_field_name("body")?;
    if block.kind() != "compound_statement" {
        return None;
    }
    let body = if let Some(forward) = walk.forward(block) {
        forward
    } else {
        walk.block(block)?;
        Body::Members(walk.sites)
    };
    Some(Definition {
        name: &node.get_doc().src[name.byte_range()],
        parameters,
        body,
    })
}

#[derive(Clone, Copy)]
enum Local<'s> {
    Object(Receiver<'s>),
    Result(Span),
    Initializing,
}

// Bound stack depth and the number of predicate witnesses copied per call.
const MAX_SCOPES: usize = 32;
const MAX_GUARDS: usize = 32;

struct Walk<'s> {
    source: &'s str,
    scopes: Vec<BTreeMap<&'s str, Local<'s>>>,
    guards: Vec<Guard<'s>>,
    sites: Vec<Site<'s>>,
}

impl<'s> Walk<'s> {
    fn new(source: &'s str) -> Self {
        Self {
            source,
            scopes: vec![BTreeMap::new()],
            guards: Vec::new(),
            sites: Vec::new(),
        }
    }

    fn text(&self, node: Node<'_>) -> &'s str {
        &self.source[node.byte_range()]
    }

    fn lookup(&self, name: Node<'_>) -> Option<Local<'s>> {
        if name.kind() != "identifier" {
            return None;
        }
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(self.text(name)).copied())
    }

    fn forward(&self, block: Node<'_>) -> Option<Body<'s>> {
        let statement = argument(block, 0)?;
        if statement.kind() != "expression_statement" || argument(block, 1).is_some() {
            return None;
        }
        let call = argument(statement, 0)?;
        if call.kind() != "call_expression" {
            return None;
        }
        let method = call.child_by_field_name("function")?;
        if method.kind() != "identifier" || self.lookup(method).is_some() {
            return None;
        }
        let args = call.child_by_field_name("arguments")?;
        let mut arguments = Vec::new();
        for arg in args
            .named_children(&mut args.walk())
            .filter(|n| !n.is_extra())
        {
            let Local::Object(receiver) = self.lookup(strip_parentheses(arg)?)? else {
                return None;
            };
            arguments.push(receiver);
        }
        Some(Body::Forward {
            callee: self.text(method),
            arguments,
            span: Span::from(call.byte_range()),
        })
    }

    fn parameters(&mut self, node: Node<'_>) -> Option<Vec<Receiver<'s>>> {
        let mut parameters = Vec::new();
        let signature = node.child_by_field_name("declarator")?;
        let params = signature.child_by_field_name("parameters")?;
        for param in params
            .named_children(&mut params.walk())
            .filter(|n| !n.is_extra())
        {
            let ty = param.child_by_field_name("type")?;
            if param.kind() != "parameter_declaration"
                || !matches!(ty.kind(), "type_identifier" | "primitive_type")
            {
                return None;
            }
            let decl = param.child_by_field_name("declarator")?;
            let (passing, name) = match decl.kind() {
                "identifier" => (Passing::Value, decl),
                "reference_declarator" if decl.child(0)?.kind() == "&" => {
                    (Passing::Reference, argument(decl, 0)?)
                }
                "pointer_declarator" => (Passing::Pointer, decl.child_by_field_name("declarator")?),
                _ => return None,
            };
            if name.kind() != "identifier" {
                return None;
            }
            let parameter = Span::from(name.byte_range());
            let qualification = if passing == Passing::Pointer {
                Qualification::Unknown
            } else {
                self.specifiers(param, ty, decl)
                    .map_or(Qualification::Unknown, |(_, site)| {
                        site.map_or(Qualification::Mutable, Qualification::Const)
                    })
            };
            let receiver = Receiver {
                qualification,
                type_name: self.text(ty),
                passing,
                parameter,
                binding: parameter,
                storage: parameter,
            };
            parameters.push(receiver);
            let key = self.text(name);
            if self
                .scopes
                .last_mut()?
                .insert(key, Local::Object(receiver))
                .is_some()
            {
                return None;
            }
        }
        Some(parameters)
    }

    fn members(&mut self, node: Node<'_>) -> Option<()> {
        self.parameters(node)?;
        let body = node.child_by_field_name("body")?;
        (body.kind() == "compound_statement").then_some(())?;
        self.block(body)
    }

    fn call(&self, node: Node<'_>) -> Option<Call<'s>> {
        let node = strip_parentheses(node)?;
        if node.kind() != "call_expression" {
            return None;
        }
        let member = node.child_by_field_name("function")?;
        let Local::Object(receiver) = self.lookup(member.child_by_field_name("argument")?)? else {
            return None;
        };
        let field = member.child_by_field_name("field")?;
        let operator = if receiver.passing == Passing::Pointer {
            "->"
        } else {
            "."
        };
        if field.kind() != "field_identifier"
            || member.child_by_field_name("operator")?.kind() != operator
        {
            return None;
        }
        let args = node.child_by_field_name("arguments")?;
        if argument(args, 1).is_some() {
            return None;
        }
        let arg = match argument(args, 0) {
            None => None,
            Some(id) => Some(match self.lookup(strip_parentheses(id)?)? {
                Local::Object(object) => object.binding,
                Local::Result(name) => name,
                Local::Initializing => return None,
            }),
        };
        Some(Call {
            span: Span::from(node.byte_range()),
            receiver,
            method: self.text(field),
            argument: arg,
        })
    }

    fn specifiers(
        &self,
        node: Node<'_>,
        ty: Node<'_>,
        declarator: Node<'_>,
    ) -> Option<(Duration, Option<Span>)> {
        let mut qualifier = None;
        let mut duration = Duration::Automatic;
        for child in node.named_children(&mut node.walk()) {
            if child == ty || child == declarator || child.is_extra() {
                continue;
            }
            match (child.kind(), self.text(child)) {
                ("type_qualifier", "const") => qualifier = Some(Span::from(child.byte_range())),
                ("storage_class_specifier", "static") if duration == Duration::Automatic => {
                    duration = Duration::Static;
                }
                ("storage_class_specifier", "thread_local") => duration = Duration::ThreadLocal,
                _ => return None,
            }
        }
        Some((duration, qualifier))
    }

    fn declaration(&mut self, node: Node<'_>) -> Option<()> {
        let ty = node.child_by_field_name("type")?;
        let init = node.child_by_field_name("declarator")?;
        let (duration, qualifier) = self.specifiers(node, ty, init)?;
        if init.kind() != "init_declarator" {
            return None;
        }
        let dest = init.child_by_field_name("declarator")?;
        let value = strip_parentheses(init.child_by_field_name("value")?)?;
        let name = match dest.kind() {
            "identifier" => dest,
            "pointer_declarator" => dest.child_by_field_name("declarator")?,
            "reference_declarator" if dest.child(0)?.kind() == "&" => argument(dest, 0)?,
            _ => return None,
        };
        if name.kind() != "identifier" {
            return None;
        }
        let key = self.text(name);
        let binding = Span::from(name.byte_range());
        // The new name is already in scope in its own initializer. Don't
        // resolve `auto x = x.read()` through a same-spelled outer binding.
        if self
            .scopes
            .last_mut()?
            .insert(key, Local::Initializing)
            .is_some()
        {
            return None;
        }
        let local =
            if dest == name && ty.kind() == "primitive_type" && value.kind() == "number_literal" {
                Local::Result(binding)
            } else if self.text(ty) != "auto" {
                return None;
            } else if value.kind() == "call_expression" && dest == name {
                let call = self.call(value)?;
                self.sites.push(Site {
                    call,
                    initializes: Some((binding, duration)),
                    guards: self.guards.clone(),
                });
                Local::Result(binding)
            } else if duration == Duration::Automatic {
                self.alias(dest, value, binding, qualifier)?
            } else {
                // A persistent alias might still name a previous invocation's object.
                return None;
            };
        self.scopes.last_mut()?.insert(key, local);
        Some(())
    }

    fn alias(
        &self,
        dest: Node<'_>,
        value: Node<'_>,
        binding: Span,
        qualifier: Option<Span>,
    ) -> Option<Local<'s>> {
        let Local::Object(mut object) = self.lookup(value)? else {
            return None;
        };
        if dest.kind() == "pointer_declarator" && object.passing != Passing::Pointer {
            return None;
        }
        object.binding = binding;
        // Copying a raw pointer still selects its pointee. Copying the
        // object itself starts new storage, even if the source was a reference.
        if dest.kind() == "identifier" && object.passing != Passing::Pointer {
            object.storage = binding;
        }
        // Plain auto drops top-level const. auto& inherits it. Either can
        // introduce a new const witness; neither recovers an unknown type.
        if object.qualification != Qualification::Unknown {
            object.qualification = match qualifier {
                Some(at) => Qualification::Const(at),
                None if dest.kind() == "identifier" => Qualification::Mutable,
                None => object.qualification,
            };
        }
        Some(Local::Object(object))
    }

    fn block(&mut self, node: Node<'_>) -> Option<()> {
        // Bound both recursion and evidence copied to a site.
        if self.scopes.len() >= MAX_SCOPES {
            return None;
        }
        let outer = self.guards.len();
        self.scopes.push(BTreeMap::new());
        if node.kind() == "compound_statement" {
            for stmt in node
                .named_children(&mut node.walk())
                .filter(|n| !n.is_extra())
            {
                self.statement(stmt)?;
            }
        } else {
            self.statement(node)?;
        }
        self.scopes.pop();
        self.guards.truncate(outer);
        Some(())
    }

    fn statement(&mut self, stmt: Node<'_>) -> Option<()> {
        match stmt.kind() {
            "declaration" => self.declaration(stmt),
            "compound_statement" => self.block(stmt),
            "expression_statement" => {
                let call = self.call(argument(stmt, 0)?)?;
                self.sites.push(Site {
                    call,
                    initializes: None,
                    guards: self.guards.clone(),
                });
                Some(())
            }
            "if_statement" => self.branch(stmt),
            _ => None,
        }
    }

    fn branch(&mut self, stmt: Node<'_>) -> Option<()> {
        let condition = stmt.child_by_field_name("condition")?;
        if condition.child_by_field_name("initializer").is_some() || self.guards.len() >= MAX_GUARDS
        {
            return None;
        }
        let expr = strip_parentheses(condition.child_by_field_name("value")?)?;
        let negated = expr.kind() == "unary_expression"
            && expr.child_by_field_name("operator")?.kind() == "!";
        let predicate = self.call(if negated {
            expr.child_by_field_name("argument")?
        } else {
            expr
        })?;
        let yes = stmt.child_by_field_name("consequence")?;
        let no = stmt.child_by_field_name("alternative");
        if no.is_none() && bare_return(yes) {
            self.guards.push(Guard {
                predicate,
                result: negated,
            });
            return Some(());
        }
        self.guards.push(Guard {
            predicate,
            result: !negated,
        });
        self.block(yes)?;
        self.guards.pop();
        if let Some(other) = no {
            self.guards.push(Guard {
                predicate,
                result: negated,
            });
            self.block(argument(other, 0)?)?;
            self.guards.pop();
        }
        Some(())
    }
}

fn bare_return(node: Node<'_>) -> bool {
    let stmt = if node.kind() == "compound_statement" && argument(node, 1).is_none() {
        argument(node, 0)
    } else {
        Some(node)
    };
    stmt.is_some_and(|n| n.kind() == "return_statement" && argument(n, 0).is_none())
}
