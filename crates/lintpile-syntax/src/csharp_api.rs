//! Bind ordinary C# parameter properties against a closed target surface.
//! Visible types are independent of known behaviors: a lookalike without a
//! contract still participates in lookup. No assembly loading or build.

pub mod compilation;

use crate::SyntaxNode;
use ast_grep_language::SupportLang;
use lintpile_core::{
    symbols::{self, Binding, Resolution, Scope},
    Inventory, Location, Span,
};
use std::{collections::BTreeMap, ptr};

/// Exact producer identifiers, not rule eligibility predicates. Keep channel,
/// patch and any configuration affecting the selected API in these keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target<'a> {
    pub api: &'a str,
    pub version: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Identity<'a> {
    /// An authoritative reference identity, not a file basename.
    pub assembly: &'a str,
    pub qualified: &'a str,
}

impl Identity<'_> {
    fn supported(self) -> bool {
        !self.assembly.trim().is_empty() && self.qualified.split('.').all(plain)
    }
}

/// A reviewed effect and its evidence, independent of source spelling.
pub struct Fact<E> {
    pub effect: E,
    pub site: Location,
}

/// An ordinary instance property on this exact type. Missing accessor facts
/// mean unknown, not absence of behavior. Excludes ref returns and proxies.
pub struct Property<'a, E> {
    pub owner: Identity<'a>,
    pub name: &'a str,
    pub get: Option<Fact<E>>,
    pub set: Option<Fact<E>>,
}

pub struct Catalog<'a, E> {
    pub target: Target<'a>,
    pub properties: Vec<Property<'a, E>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Get,
    Set,
}

/// Evidence for one syntactic use. Does not prove the method or accessor ran.
pub struct Bound<'a, 't, E> {
    pub target: Target<'a>,
    pub parameter: SyntaxNode<'t>,
    pub access: SyntaxNode<'t>,
    pub import: Option<&'a Location>,
    pub declaration: &'a Location,
    pub property: &'a Property<'a, E>,
    pub role: Role,
    pub fact: &'a Fact<E>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    Target,
    Partial,
    Unsupported,
    Conflict,
    MissingType,
    MissingContract,
}

/// Index once per compilation and target, independently of file imports.
pub struct Surface<'a, E> {
    target: Target<'a>,
    scopes: BTreeMap<&'a str, Scope<&'a str, String, Identity<'a>>>,
    properties: BTreeMap<(Identity<'a>, &'a str), &'a Property<'a, E>>,
}

/// File-level usings and one non-generic, non-partial global class containing
/// only ordinary methods. All occurrences must belong to this original tree.
pub struct File<'a, 't, E> {
    root: SyntaxNode<'t>,
    surface: &'a Surface<'a, E>,
    imports: Imports,
}

struct Selected<'a> {
    owner: Identity<'a>,
    declaration: &'a Location,
    import: Option<&'a Location>,
}

fn plain(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
        && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
}

fn id(n: &SyntaxNode<'_>) -> Result<String, Gap> {
    if n.kind() != "identifier" || !plain(&n.text()) {
        return Err(Gap::Unsupported);
    }
    Ok(n.text().into_owned())
}

fn qualified(n: &SyntaxNode<'_>) -> Result<(bool, String), Gap> {
    if !matches!(
        n.kind().as_ref(),
        "identifier" | "qualified_name" | "alias_qualified_name"
    ) {
        return Err(Gap::Unsupported);
    }
    let text = n.text();
    let global = text.strip_prefix("global::");
    let path = global.unwrap_or(&text);
    if !path.split('.').all(plain) {
        return Err(Gap::Unsupported);
    }
    Ok((global.is_some(), path.to_owned()))
}

#[derive(Default)]
struct Imports {
    aliases: BTreeMap<String, (String, Location)>,
    namespaces: BTreeMap<String, Location>,
    class: String,
}

fn imports(unit: &str, root: &SyntaxNode<'_>) -> Result<Imports, Gap> {
    if *root.lang() != SupportLang::CSharp
        || root.kind() != "compilation_unit"
        || root.get_inner_node().has_error()
    {
        return Err(Gap::Unsupported);
    }
    let mut result = Imports::default();
    for node in root.named_children().filter(|n| n.kind() != "comment") {
        match node.kind().as_ref() {
            "using_directive" => {
                if node
                    .children()
                    .any(|n| matches!(n.kind().as_ref(), "static" | "global" | "unsafe"))
                {
                    return Err(Gap::Unsupported);
                }
                let site = Location::file(unit)
                    .with_span(Span::new(node.range().start, node.range().end), None);
                let parts: Vec<_> = node
                    .named_children()
                    .filter(|n| n.kind() != "comment")
                    .collect();
                let duplicate = match parts.as_slice() {
                    [ns] => result.namespaces.insert(qualified(ns)?.1, site).is_some(),
                    [alias, ty] => result
                        .aliases
                        .insert(id(alias)?, (qualified(ty)?.1, site))
                        .is_some(),
                    _ => return Err(Gap::Unsupported),
                };
                if duplicate {
                    return Err(Gap::Conflict);
                }
            }
            "class_declaration" if result.class.is_empty() => {
                result.class = id(&node.field("name").ok_or(Gap::Unsupported)?)?;
                if node.named_children().any(|n| match n.kind().as_ref() {
                    "identifier" | "declaration_list" | "comment" => false,
                    "modifier" => n.text() == "partial",
                    _ => true,
                }) || node
                    .field("body")
                    .ok_or(Gap::Unsupported)?
                    .named_children()
                    .any(|n| n.kind() != "comment" && n.kind() != "method_declaration")
                {
                    return Err(Gap::Unsupported);
                }
            }
            _ => return Err(Gap::Unsupported),
        }
    }
    if result.class.is_empty() {
        return Err(Gap::Unsupported);
    }
    Ok(result)
}

impl<'a, E> Surface<'a, E> {
    /// Supply all visible top-level types in the relevant namespaces for this
    /// exact compilation, including project types and types without contracts.
    /// Require valid input, no implicit/global imports, nested types, type
    /// forwarding, dynamic binding or hidden dispatch. Rebuild on changes to
    /// the target, references, declarations, visibility or reviewed facts.
    pub fn new(
        target: Target<'a>,
        inventory: Inventory,
        types: impl IntoIterator<Item = (Identity<'a>, Location)>,
        catalog: &'a Catalog<'a, E>,
    ) -> Result<Self, Gap> {
        if target != catalog.target
            || target.api.trim().is_empty()
            || target.version.trim().is_empty()
        {
            return Err(Gap::Target);
        }
        if inventory != Inventory::Complete {
            return Err(Gap::Partial);
        }
        let mut namespaces = BTreeMap::<_, Vec<_>>::new();
        for (ty, site) in types {
            if !ty.supported() {
                return Err(Gap::Unsupported);
            }
            let (ns, name) = split(ty.qualified);
            namespaces.entry(ns).or_default().push((
                name.to_owned(),
                Binding::Declaration(ty),
                site,
            ));
        }
        let scopes = namespaces
            .into_iter()
            .map(|(ns, entries)| (ns, Scope::new(inventory, entries)))
            .collect();
        let mut properties = BTreeMap::new();
        for property in &catalog.properties {
            if properties
                .insert((property.owner, property.name), property)
                .is_some()
            {
                return Err(Gap::Conflict);
            }
        }
        Ok(Self {
            target,
            scopes,
            properties,
        })
    }

    /// Resolve file-local imports once. Keep `unit` and this tree from the
    /// same source snapshot as the surface.
    pub fn bind<'t>(&self, unit: &str, root: &SyntaxNode<'t>) -> Result<File<'_, 't, E>, Gap> {
        Ok(File {
            root: root.clone(),
            surface: self,
            imports: imports(unit, root)?,
        })
    }

    fn lookup(&self, ns: &str, name: &str) -> Result<Option<Selected<'_>>, Gap> {
        let Some((&scope, _)) = self.scopes.get_key_value(ns) else {
            return Ok(None);
        };
        match symbols::resolve(&self.scopes, &[scope], &name.to_owned()).resolution {
            Resolution::Found { declaration, site } => Ok(Some(Selected {
                owner: *declaration,
                declaration: site,
                import: None,
            })),
            Resolution::Conflict(_) => Err(Gap::Conflict),
            Resolution::Missing => Ok(None),
            Resolution::Cycle | Resolution::Unknown => Err(Gap::Partial),
        }
    }
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('.').unwrap_or(("", path))
}

impl<'t, E> File<'_, 't, E> {
    fn select(&self, ty: &SyntaxNode<'_>) -> Result<Selected<'_>, Gap> {
        let (absolute, path) = qualified(ty)?;
        let (ns, name) = split(&path);
        if path == self.imports.class {
            return Err(Gap::Conflict);
        }
        if absolute || !ns.is_empty() {
            // Don't silently bypass a type or alias in a dotted name.
            let first = path.split('.').next().ok_or(Gap::Unsupported)?;
            if !absolute
                && (first == self.imports.class
                    || self.imports.aliases.contains_key(first)
                    || self.surface.lookup("", first)?.is_some())
            {
                return Err(Gap::Conflict);
            }
            return self.surface.lookup(ns, name)?.ok_or(Gap::MissingType);
        }
        let global = self.surface.lookup("", name)?;
        if let Some((alias, site)) = self.imports.aliases.get(name) {
            if global.is_some() {
                return Err(Gap::Conflict);
            }
            let (ns, short) = split(alias);
            let mut hit = self.surface.lookup(ns, short)?.ok_or(Gap::MissingType)?;
            hit.import = Some(site);
            return Ok(hit);
        }
        if let Some(hit) = global {
            return Ok(hit);
        }
        // Imported namespaces compete in a single layer, not search order.
        let mut selected = None;
        for (ns, site) in &self.imports.namespaces {
            if let Some(mut hit) = self.surface.lookup(ns, name)? {
                if selected.is_some() {
                    return Err(Gap::Conflict);
                }
                hit.import = Some(site);
                selected = Some(hit);
            }
        }
        selected.ok_or(Gap::MissingType)
    }

    /// Resolve a direct `parameter.property` occurrence in this tree. A
    /// setter on the element or on a nested member still reads the property.
    pub fn resolve(&self, access: &SyntaxNode<'t>) -> Result<Bound<'_, 't, E>, Gap> {
        if !ptr::eq(self.root.get_doc(), access.get_doc())
            || access.kind() != "member_access_expression"
            || !access.children().any(|n| n.kind() == ".")
        {
            return Err(Gap::Unsupported);
        }
        let name = id(&access.field("name").ok_or(Gap::Unsupported)?)?;
        let receiver = access.field("expression").ok_or(Gap::Unsupported)?;
        let receiver = id(&ungroup(receiver)?)?;
        let (method, role) = context(access)?;
        let parameter = parameter(&method, &receiver)?;
        let Selected {
            owner,
            declaration,
            import,
        } = self.select(&parameter.field("type").ok_or(Gap::Unsupported)?)?;
        let property = *self
            .surface
            .properties
            .get(&(owner, name.as_str()))
            .ok_or(Gap::MissingContract)?;
        let fact = match role {
            Role::Get => property.get.as_ref(),
            Role::Set => property.set.as_ref(),
        }
        .ok_or(Gap::MissingContract)?;
        Ok(Bound {
            target: self.surface.target,
            parameter,
            access: access.clone(),
            import,
            declaration,
            property,
            role,
            fact,
        })
    }
}

fn ungroup(mut n: SyntaxNode<'_>) -> Result<SyntaxNode<'_>, Gap> {
    while n.kind() == "parenthesized_expression" {
        let inner = n
            .named_children()
            .find(|c| c.kind() != "comment")
            .ok_or(Gap::Unsupported)?;
        n = inner;
    }
    Ok(n)
}

fn parameter<'t>(method: &SyntaxNode<'t>, receiver: &str) -> Result<SyntaxNode<'t>, Gap> {
    if method
        .named_children()
        .any(|c| c.kind() == "type_parameter_list")
    {
        return Err(Gap::Unsupported);
    }
    let mut found = None;
    for p in method
        .field("parameters")
        .ok_or(Gap::Unsupported)?
        .named_children()
        .filter(|n| n.kind() != "comment")
    {
        if p.kind() != "parameter" || p.children().any(|n| n.kind() == "modifier") {
            return Err(Gap::Unsupported);
        }
        let name = id(&p.field("name").ok_or(Gap::Unsupported)?)?;
        if name == receiver && found.replace(p).is_some() {
            return Err(Gap::Conflict);
        }
    }
    found.ok_or(Gap::Unsupported)
}

fn context<'t>(access: &SyntaxNode<'t>) -> Result<(SyntaxNode<'t>, Role), Gap> {
    let mut role = Role::Get;
    // Only grouping preserves the property as a possible assignment target.
    // In `(r.material=m).color=tint` the inner setter stays a setter.
    let mut direct = true;
    let mut child = access.clone();
    for parent in access.ancestors().take(64) {
        match parent.kind().as_ref() {
            "assignment_expression" if parent.children().any(|n| n.kind() == "=") => {
                if direct
                    && parent
                        .field("left")
                        .is_some_and(|n| n.node_id() == child.node_id())
                {
                    role = Role::Set;
                }
                direct = false;
            }
            "member_access_expression" | "element_access_expression" => direct = false,
            "postfix_unary_expression" | "prefix_unary_expression" if !direct => {}
            "parenthesized_expression"
            | "variable_declarator"
            | "variable_declaration"
            | "local_declaration_statement"
            | "expression_statement"
            | "block" => {}
            "method_declaration" if child.kind() == "block" => return Ok((parent, role)),
            _ => return Err(Gap::Unsupported),
        }
        child = parent;
    }
    Err(Gap::Unsupported)
}
