//! Nonvirtual member lookup for one closed set of unqualified class names.
//! The caller proves the receiver's static type and lvalue qualification.
//! The storage identity or the dynamic type alone cannot supply either fact.

use super::{
    arguments, checked_root, identifier, parameters, select, text, Argument, Candidate, Gap,
    Scalar, Site,
};
use crate::{cpp_receivers as written, SyntaxNode};
use lintpile_core::Inventory;
use std::{collections::BTreeMap, ptr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    Mutable,
    Const,
}

/// A nonvolatile lvalue at this use. No conversions or proxy dereferencing.
#[derive(Clone, Copy)]
pub struct Receiver<'a> {
    pub class: &'a str,
    pub access: Access,
}

impl<'t> TryFrom<written::Receiver<'t>> for Receiver<'t> {
    type Error = Gap;

    fn try_from(object: written::Receiver<'t>) -> Result<Self, Gap> {
        use written::Qualification;
        let access = match object.qualification {
            Qualification::Mutable => Access::Mutable,
            Qualification::Const(_) => Access::Const,
            Qualification::Unknown => return Err(Gap::Unsupported),
        };
        Ok(Self {
            class: object.type_name,
            access,
        })
    }
}

/// Preserve storage and guard evidence even when a call cannot be bound.
pub struct ResolvedSite<'t> {
    pub site: written::Site<'t>,
    pub binding: Result<Binding<'t>, Gap>,
}

#[must_use]
pub struct Sites<'t> {
    pub sites: Vec<ResolvedSite<'t>>,
    /// Partial if the receiver walk was partial or any site failed to bind.
    pub inventory: Inventory,
}

pub struct Step<'t> {
    pub class: Site<'t>,
    /// The using-declaration in this class that extended the overload set.
    pub using: Option<SyntaxNode<'t>>,
}

pub struct Binding<'t> {
    pub call: Site<'t>,
    pub receiver: SyntaxNode<'t>,
    pub access: Access,
    /// Qualification of the selected member, not a claim about mutation.
    pub method_access: Access,
    /// From the static class to where lookup stopped, not a runtime trace.
    pub lookup: Vec<Step<'t>>,
    pub declaration: Site<'t>,
    pub definition: Site<'t>,
    pub arguments: Vec<Argument<'t>>,
}

type Signature = (Access, Vec<Scalar>);

struct Method<'t> {
    result: &'t str,
    declaration: Site<'t>,
    definition: Option<Site<'t>>,
}

#[derive(Default)]
struct Group<'t> {
    using: Option<SyntaxNode<'t>>,
    local: BTreeMap<Signature, Method<'t>>,
}

struct Class<'t> {
    site: Site<'t>,
    base: Option<&'t str>,
    groups: BTreeMap<&'t str, Group<'t>>,
}

pub struct Members<'t> {
    roots: BTreeMap<&'t str, SyntaxNode<'t>>,
    classes: BTreeMap<&'t str, Class<'t>>,
}

impl<'t> Members<'t> {
    /// Supply one valid, complete snapshot with each global class definition
    /// once, after accounting for includes and target selection. IDs identify
    /// source buffers. Omitted evidence must be supplied as `None`. No templates,
    /// macros, virtual functions, nonpublic methods or multiple inheritance.
    /// Support ordinary public methods, simple primitive fields, and direct
    /// base using-declarations. Inspect at most 32 classes per lookup.
    pub fn new(inputs: BTreeMap<&'t str, Option<SyntaxNode<'t>>>) -> Result<Self, Gap> {
        let mut classes = BTreeMap::new();
        let mut roots = BTreeMap::new();
        let mut bodies = Vec::new();
        for (unit, input) in inputs {
            let root = checked_root(input)?;
            for node in root.named_children().filter(|n| !n.is_extra()) {
                match node.kind().as_ref() {
                    "class_specifier" | "struct_specifier" => {
                        let name = node.field("name").ok_or(Gap::Unsupported)?;
                        let key = identifier(&name).ok_or(Gap::Unsupported)?;
                        if node.field("body").is_some() {
                            let class = parse_class(unit, &node).ok_or(Gap::Unsupported)?;
                            if classes.insert(key, class).is_some() {
                                return Err(Gap::MultipleDefinitions);
                            }
                        }
                    }
                    "function_definition" => {
                        let id = node
                            .field("declarator")
                            .and_then(|d| d.field("declarator"))
                            .ok_or(Gap::Unsupported)?;
                        if id.kind() == "qualified_identifier" {
                            bodies.push(Site { unit, node });
                        }
                    }
                    "declaration" | "static_assert_declaration" => {}
                    _ => return Err(Gap::Unsupported),
                }
            }
            roots.insert(unit, root);
        }
        for site in bodies {
            let sig = signature(&site.node).ok_or(Gap::Unsupported)?;
            let owner = sig.id.field("scope").ok_or(Gap::Unsupported)?;
            let name = sig.id.field("name").ok_or(Gap::Unsupported)?;
            let method = classes
                .get_mut(text(&owner))
                .and_then(|c| c.groups.get_mut(text(&name)))
                .and_then(|g| g.local.get_mut(&sig.key))
                .ok_or(Gap::IncompleteTarget)?;
            if method.result != sig.result {
                return Err(Gap::Unsupported);
            }
            if method.definition.replace(site).is_some() {
                return Err(Gap::MultipleDefinitions);
            }
        }
        Ok(Self { roots, classes })
    }

    /// Bind the [receiver walk](crate::cpp_receivers)'s statement and
    /// initializer sites in one indexed caller. The caller must establish
    /// that the simple type names denote the indexed classes directly.
    /// Guards remain conditions on each site, not standalone executions.
    pub fn resolve_sites(
        &self,
        caller: &str,
        mut classify: impl FnMut(&SyntaxNode<'t>) -> Option<Scalar>,
    ) -> Result<Sites<'t>, Gap> {
        let root = self.roots.get(caller).ok_or(Gap::IncompleteTarget)?;
        let facts = written::from_root(root);
        let mut inventory = facts.inventory;
        let mut sites = Vec::with_capacity(facts.sites.len());
        // Both streams are in source order. Join only within this tree and
        // consume each node at most once, including calls outside the subset.
        let mut calls = root.dfs().filter(|n| n.kind() == "call_expression");
        for site in facts.sites {
            let at = site.call.span;
            let call = calls
                .find(|n| n.range() == (at.start..at.end))
                .ok_or(Gap::Unsupported)?;
            let binding = Receiver::try_from(site.call.receiver)
                .and_then(|receiver| self.resolve(caller, &call, receiver, &mut classify));
            if binding.is_err() {
                inventory = Inventory::Partial;
            }
            sites.push(ResolvedSite { site, binding });
        }
        Ok(Sites { sites, inventory })
    }

    /// Resolve `object.method(args)` in the original caller tree. Supply a
    /// resolved type for this identifier and scalar types as for `Target::resolve`.
    /// Unknown argument types, ambiguous conversions and missing bodies are gaps.
    pub fn resolve(
        &self,
        caller: &str,
        call: &SyntaxNode<'t>,
        receiver: Receiver<'_>,
        classify: impl FnMut(&SyntaxNode<'t>) -> Option<Scalar>,
    ) -> Result<Binding<'t>, Gap> {
        let (&unit, root) = self
            .roots
            .get_key_value(caller)
            .ok_or(Gap::IncompleteTarget)?;
        if !ptr::eq(root.get_doc(), call.get_doc()) || call.kind() != "call_expression" {
            return Err(Gap::Unsupported);
        }
        let member = call.field("function").ok_or(Gap::Unsupported)?;
        let object = member.field("argument").ok_or(Gap::Unsupported)?;
        let field = member.field("field").ok_or(Gap::Unsupported)?;
        if member.kind() != "field_expression"
            || object.kind() != "identifier"
            || field.kind() != "field_identifier"
            || !member.children().any(|n| n.kind() == ".")
        {
            return Err(Gap::Unsupported);
        }
        let name = identifier(&field).ok_or(Gap::Unsupported)?;
        let args = arguments(call, classify)?;
        let (lookup, visible) = self.lookup(receiver.class, name)?;
        let candidates = visible.iter().filter_map(|(key, &method)| {
            let (access, params) = (key.0, &key.1);
            if receiver.access == Access::Const && access == Access::Mutable {
                return None;
            }
            Some(Candidate {
                params,
                adds_const: access != receiver.access,
                value: (access, method),
            })
        });
        let ((access, method), arguments) = select(args, candidates)?;
        Ok(Binding {
            call: Site {
                unit,
                node: call.clone(),
            },
            receiver: object,
            access: receiver.access,
            method_access: access,
            lookup,
            arguments,
            declaration: method.declaration.clone(),
            definition: method.definition.clone().ok_or(Gap::MissingDefinition)?,
        })
    }

    fn lookup(
        &self,
        start: &str,
        name: &str,
    ) -> Result<(Vec<Step<'t>>, BTreeMap<&Signature, &Method<'t>>), Gap> {
        // Check the entire chain even behind a hiding declaration: an unseen
        // virtual in a base could make an apparently ordinary method virtual.
        let mut chain = Vec::new();
        let mut next = Some(start);
        while let Some(key) = next {
            if chain.len() == 32 {
                return Err(Gap::Unsupported);
            }
            let class = self.classes.get(key).ok_or(Gap::IncompleteTarget)?;
            chain.push(class);
            next = class.base;
        }
        let mut lookup = Vec::new();
        let mut visible = BTreeMap::new();
        for class in chain {
            let group = class.groups.get(name);
            lookup.push(Step {
                class: class.site.clone(),
                using: group.and_then(|g| g.using.clone()),
            });
            let Some(group) = group else { continue };
            // A using-declaration imports the base set except signatures
            // already declared in a more derived class. Do this before arity
            // and const filtering, never as a fallback after failed selection.
            for (key, method) in &group.local {
                visible.entry(key).or_insert(method);
            }
            if group.using.is_none() {
                return Ok((lookup, visible));
            }
        }
        Err(Gap::NoViableDeclaration)
    }
}

fn children<'t>(node: &SyntaxNode<'t>) -> Vec<SyntaxNode<'t>> {
    node.children().filter(|n| !n.is_extra()).collect()
}

fn base<'t>(clause: &SyntaxNode<'t>, public: bool) -> Option<&'t str> {
    let parts = children(clause);
    let name = match parts.as_slice() {
        [_, name] if public => name,
        [_, access, name] if text(access) == "public" => name,
        _ => return None,
    };
    if name.kind() != "type_identifier" {
        return None;
    }
    identifier(name)
}

struct Parsed<'t> {
    id: SyntaxNode<'t>,
    key: Signature,
    result: &'t str,
}

fn signature<'t>(node: &SyntaxNode<'t>) -> Option<Parsed<'t>> {
    for part in children(node) {
        match part.kind().as_ref() {
            "primitive_type" | "function_declarator" | "compound_statement" | ";" => {}
            "type_qualifier" if text(&part) == "constexpr" => {}
            _ => return None,
        }
    }
    let decl = node.field("declarator")?;
    let parts = children(&decl);
    let access = match parts.as_slice() {
        [_, _] => Access::Mutable,
        [_, _, qualifier] if text(qualifier) == "const" => Access::Const,
        _ => return None,
    };
    let id = decl.field("declarator")?;
    let params = parameters(&decl.field("parameters")?)?;
    Some(Parsed {
        id,
        key: (access, params),
        result: text(&node.field("type")?),
    })
}

// A field is not a method, but it can still stop lookup of a base method.
fn plain_field<'t>(node: &SyntaxNode<'t>) -> Option<&'t str> {
    if node.kind() != "field_declaration" {
        return None;
    }
    let parts = children(node);
    let [ty, name, end] = parts.as_slice() else {
        return None;
    };
    if ty.kind() != "primitive_type" || name.kind() != "field_identifier" || end.kind() != ";" {
        return None;
    }
    identifier(name)
}

fn parse_class<'t>(unit: &'t str, node: &SyntaxNode<'t>) -> Option<Class<'t>> {
    let mut public = node.kind() == "struct_specifier";
    let mut parent = None;
    for part in node.named_children().filter(|n| !n.is_extra()) {
        match part.kind().as_ref() {
            "type_identifier" | "field_declaration_list" => {}
            "base_class_clause" => parent = Some(base(&part, public)?),
            _ => return None,
        }
    }
    let mut groups = BTreeMap::<_, Group<'t>>::new();
    for item in node
        .field("body")?
        .named_children()
        .filter(|n| !n.is_extra())
    {
        if item.kind() == "access_specifier" {
            public = text(&item) == "public";
            continue;
        }
        if let Some(field) = plain_field(&item) {
            groups.entry(field).or_default();
            continue;
        }
        if !public {
            return None;
        }
        if item.kind() == "using_declaration" {
            let path = item.named_children().find(|n| !n.is_extra())?;
            if text(&path.field("scope")?) != parent? {
                return None;
            }
            let name = identifier(&path.field("name")?)?;
            groups.entry(name).or_default().using = Some(item);
            continue;
        }
        if !matches!(
            item.kind().as_ref(),
            "field_declaration" | "function_definition"
        ) {
            return None;
        }
        let sig = signature(&item)?;
        if sig.id.kind() != "field_identifier" {
            return None;
        }
        let name = identifier(&sig.id)?;
        let declaration = Site { unit, node: item };
        let definition = declaration.node.field("body").map(|_| declaration.clone());
        let method = Method {
            declaration,
            definition,
            result: sig.result,
        };
        if groups
            .entry(name)
            .or_default()
            .local
            .insert(sig.key, method)
            .is_some()
        {
            return None;
        }
    }
    Some(Class {
        site: Site {
            unit,
            node: node.clone(),
        },
        base: parent,
        groups,
    })
}
