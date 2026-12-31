//! Possible chains of written Rust calls within one source file. Not name
//! resolution: the caller must check for shadowing, aliases and configuration.
//! Edges say nothing about execution order or whether a branch actually runs.
//!
//! ```
//! use ast_grep_language::{LanguageExt, SupportLang};
//! use lintpile_core::coverage::Coverage;
//! use lintpile_syntax::rust_calls::WrittenCalls;
//!
//! let tree = SupportLang::Rust.ast_grep(
//!     "fn tick() { upload(); } fn upload() { renderer::flush(); }");
//! let calls = WrittenCalls::collect(&tree.root(), "frame.rs").unwrap();
//! let paths = calls.paths_from("tick").unwrap();
//! let flush = String::from("renderer::flush");
//! let Coverage::Covered(chain) = paths.witness(&flush) else { panic!() };
//! assert_eq!(chain.first.to, "upload");
//! assert_eq!(chain.rest[0].to, flush);
//! ```
use crate::SyntaxNode;
use ast_grep_language::SupportLang;
use lintpile_core::{
    graph::{ConditionalGraph, Edge, Guard, Paths},
    Inventory, Location, Span,
};
use std::collections::{BTreeMap, BTreeSet};

/// Unique top-level functions and methods on simple named types. Names such as
/// `Pack::run` intentionally do not distinguish competing trait impls: a
/// duplicate definition is unavailable rather than joining the bodies.
pub struct WrittenCalls {
    definitions: BTreeSet<String>,
    targets: BTreeSet<String>,
    graph: ConditionalGraph<String, (), ()>,
}

impl WrittenCalls {
    /// Index once per parsed Rust file. Reject recovered syntax. Include
    /// calls in closures as written candidates, not nested function bodies.
    /// Unsupported sites make negative evidence partial for the whole file.
    pub fn collect(root: &SyntaxNode<'_>, path: &str) -> Option<Self> {
        if root.lang() != &SupportLang::Rust
            || root.kind() != "source_file"
            || root.get_inner_node().has_error()
        {
            return None;
        }
        let mut functions = BTreeMap::new();
        let mut inventory = Inventory::Complete;
        for function in root.dfs().filter(|n| n.kind() == "function_item") {
            let parent = function.parent()?;
            let owner = if parent.kind() == "source_file" {
                None
            } else if let Some(ty) = impl_type(&parent) {
                Some(ty)
            } else {
                inventory = Inventory::Partial;
                continue;
            };
            let id = function.field("name")?.text().into_owned();
            let name = match &owner {
                Some(ty) => format!("{ty}::{id}"),
                None => id,
            };
            functions
                .entry(name)
                .and_modify(|body| {
                    *body = None;
                    inventory = Inventory::Partial;
                })
                .or_insert(Some((owner, function.field("body")?)));
        }
        let mut edges = Vec::new();
        let mut targets = BTreeSet::new();
        let mut definitions = BTreeSet::new();
        for (name, definition) in functions {
            let Some((owner, body)) = definition else {
                continue;
            };
            let mut pending = vec![body];
            while let Some(node) = pending.pop() {
                match node.kind().as_ref() {
                    "function_item" | "impl_item" | "mod_item" | "trait_item"
                    | "macro_invocation" => {
                        inventory = Inventory::Partial;
                        continue;
                    }
                    "call_expression" => {
                        let callee = node.field("function")?;
                        if let Some(to) = target(&callee, owner.as_deref()) {
                            targets.insert(to.clone());
                            let range = callee.range();
                            edges.push(Edge {
                                from: name.clone(),
                                to,
                                kind: (),
                                guard: Guard::Always,
                                site: Location::file(path)
                                    .with_span(Span::new(range.start, range.end), None),
                            });
                        } else {
                            inventory = Inventory::Partial;
                        }
                    }
                    _ => {}
                }
                pending.extend(node.named_children());
            }
            definitions.insert(name);
        }
        if !targets.is_subset(&definitions) {
            inventory = Inventory::Partial;
        }
        Some(Self {
            definitions,
            targets,
            graph: ConditionalGraph::new(inventory, edges),
        })
    }

    pub fn targets(&self) -> &BTreeSet<String> {
        &self.targets
    }

    /// Find callers of a written target, including external names without a
    /// local body. `None` means no such spelling was recorded, not proof of absence.
    pub fn paths_to(&self, target: &str) -> Option<Paths<'_, String, (), ()>> {
        Some(
            self.graph
                .paths_to(self.targets.get(target)?, &(), |()| true),
        )
    }

    /// `None` means no unique body. A covered witness gives the callee byte
    /// range at every hop. Unknown edges cannot erase a supported chain.
    pub fn paths_from(&self, root: &str) -> Option<Paths<'_, String, (), ()>> {
        Some(
            self.graph
                .paths_from(self.definitions.get(root)?, &(), |()| true),
        )
    }
}

fn impl_type(parent: &SyntaxNode<'_>) -> Option<String> {
    let item = parent.parent()?;
    if parent.kind() != "declaration_list"
        || item.kind() != "impl_item"
        || item.parent()?.kind() != "source_file"
    {
        return None;
    }
    let ty = item.field("type")?;
    (ty.kind() == "type_identifier").then(|| ty.text().into_owned())
}

fn target(callee: &SyntaxNode<'_>, owner: Option<&str>) -> Option<String> {
    let function = if callee.kind() == "generic_function" {
        callee.field("function")?
    } else {
        callee.clone()
    };
    match function.kind().as_ref() {
        "identifier" => Some(function.text().into_owned()),
        "field_expression" if function.field("value")?.kind() == "self" => {
            Some(format!("{}::{}", owner?, function.field("field")?.text()))
        }
        "scoped_identifier" => {
            let mut parts = Vec::new();
            let mut current = function;
            while current.kind() == "scoped_identifier" {
                parts.push(current.field("name")?.text().into_owned());
                let Some(prefix) = current.field("path") else {
                    break;
                };
                current = prefix;
            }
            match current.kind().as_ref() {
                "identifier" if current.text() == "Self" => parts.push(owner?.to_owned()),
                "identifier" | "crate" | "super" => {
                    parts.push(current.text().into_owned());
                }
                // Leading :: or self::, not a method receiver.
                "scoped_identifier" | "self" => {}
                _ => return None,
            }
            parts.reverse();
            Some(parts.join("::"))
        }
        _ => None,
    }
}
