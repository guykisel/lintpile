//! Top-level type competitors for one trusted compilation and proposed snapshot.
//! No assembly loading, filesystem discovery or inference from the API catalog.
use super::{id, qualified, Catalog, Gap, Identity, Surface, Target};
use crate::SyntaxNode;
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{Inventory, LintpileConfig, Location, SnapshotFiles, Span, WorkspaceContext};
use std::collections::{BTreeMap, BTreeSet};

/// Producer identity. `revision` must identify this exact set of inputs,
/// references, visibility and compilation options, not just the engine version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Compilation<'a> {
    pub target: Target<'a>,
    pub assembly: &'a str,
    pub revision: &'a str,
}

/// Authoritative project-relative source membership, not the files we could read.
#[derive(Clone, Copy)]
pub struct Sources<'a> {
    pub compilation: Compilation<'a>,
    pub inventory: Inventory,
    pub paths: &'a [&'a str],
}

/// All visible ordinary top-level reference types, including those without
/// API facts. Mark incomplete for uncertain visibility or missing summaries.
#[derive(Clone, Copy)]
pub struct References<'a> {
    pub compilation: Compilation<'a>,
    pub inventory: Inventory,
    pub types: &'a [(Identity<'a>, Location)],
}

/// Keep source and imported declarations separate even when their names match.
pub struct VisibleTypes<'a> {
    key: Compilation<'a>,
    local: BTreeMap<String, Location>,
    references: &'a [(Identity<'a>, Location)],
}

impl<'a> VisibleTypes<'a> {
    /// The producer must attest that both inputs belong to this snapshot.
    /// Unsupported generated or conditional inputs must not be silently omitted.
    pub fn collect(
        workspace: &WorkspaceContext,
        config: &LintpileConfig,
        sources: Sources<'a>,
        references: References<'a>,
    ) -> Result<Self, Gap> {
        let key = sources.compilation;
        if key != references.compilation
            || key.assembly.trim().is_empty()
            || key.revision.trim().is_empty()
        {
            return Err(Gap::Target);
        }
        if sources.inventory != Inventory::Complete || references.inventory != Inventory::Complete {
            return Err(Gap::Partial);
        }
        if references
            .types
            .iter()
            .any(|(ty, _)| ty.assembly == key.assembly || !ty.supported())
        {
            return Err(Gap::Unsupported);
        }
        let mut active = BTreeSet::new();
        for &path in sources.paths {
            if !std::path::Path::new(path)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("cs"))
                || path.contains(['\\', ':', '\0'])
                || path.split('/').any(|s| matches!(s, "" | "." | ".."))
            {
                return Err(Gap::Unsupported);
            }
            if !active.insert(path) {
                return Err(Gap::Conflict);
            }
        }
        let files = SnapshotFiles::new(workspace, config, |path| {
            active.contains(path.as_str()).then_some(path.as_str())
        });
        // Duplicate summaries invalidate the manifest join before any reads,
        // even when another active path is missing or malformed.
        if files.has_duplicates() {
            return Err(Gap::Conflict);
        }
        let mut local = BTreeMap::new();
        for path in active {
            let text = files.text(path).map_err(|_| Gap::Partial)?;
            let tree = SupportLang::CSharp.ast_grep(&text);
            declarations(path, &tree.root(), &mut local)?;
        }
        Ok(Self {
            key,
            local,
            references: references.types,
        })
    }

    /// All current-compilation definitions, including types without contracts.
    pub fn declarations(&self) -> impl Iterator<Item = (Identity<'_>, &Location)> {
        self.local.iter().map(|(qualified, site)| {
            (
                Identity {
                    assembly: self.key.assembly,
                    qualified,
                },
                site,
            )
        })
    }

    /// A current-source definition wins over the same fully qualified imported
    /// type (CS0436), even if only the import has a known contract. Remaining
    /// imports still compete (CS0433). Do not apply this across compilations.
    pub fn surface<'s, E>(&'s self, catalog: &'s Catalog<'s, E>) -> Result<Surface<'s, E>, Gap> {
        let local = self.declarations().map(|(ty, site)| (ty, site.clone()));
        let imports = self
            .references
            .iter()
            .filter(|(ty, _)| !self.local.contains_key(ty.qualified))
            .cloned();
        Surface::new(
            self.key.target,
            Inventory::Complete,
            local.chain(imports),
            catalog,
        )
    }
}

fn declarations(
    path: &str,
    root: &SyntaxNode<'_>,
    local: &mut BTreeMap<String, Location>,
) -> Result<(), Gap> {
    if root.get_inner_node().has_error() || root.dfs().any(|n| affects_compilation(&n)) {
        return Err(Gap::Unsupported);
    }
    let mut pending = vec![(root.clone(), String::new())];
    while let Some((body, prefix)) = pending.pop() {
        let mut namespace = prefix;
        for node in body.named_children() {
            match node.kind().as_ref() {
                "comment" | "using_directive" => (),
                "namespace_declaration" | "file_scoped_namespace_declaration" => {
                    let (absolute, name) = qualified(&node.field("name").ok_or(Gap::Unsupported)?)?;
                    if absolute || namespace.len() + name.len() >= 1024 {
                        return Err(Gap::Unsupported);
                    }
                    if node.kind() == "file_scoped_namespace_declaration" {
                        if body.kind() != "compilation_unit" || !namespace.is_empty() {
                            return Err(Gap::Unsupported);
                        }
                        namespace = format!("{name}.");
                    } else {
                        pending.push((
                            node.field("body").ok_or(Gap::Unsupported)?,
                            format!("{namespace}{name}."),
                        ));
                    }
                }
                "class_declaration"
                | "struct_declaration"
                | "interface_declaration"
                | "enum_declaration" => {
                    insert_type(path, &namespace, &node, local)?;
                }
                _ => return Err(Gap::Unsupported),
            }
        }
    }
    Ok(())
}

fn insert_type(
    path: &str,
    namespace: &str,
    node: &SyntaxNode<'_>,
    local: &mut BTreeMap<String, Location>,
) -> Result<(), Gap> {
    if node.named_children().any(|c| {
        c.kind() == "type_parameter_list"
            || (c.kind() == "modifier" && matches!(c.text().as_ref(), "file" | "partial"))
    }) {
        return Err(Gap::Unsupported);
    }
    if node.field("body").is_some_and(|body| {
        body.named_children().any(|member| {
            matches!(
                member.kind().as_ref(),
                "class_declaration"
                    | "struct_declaration"
                    | "interface_declaration"
                    | "enum_declaration"
                    | "record_declaration"
                    | "delegate_declaration"
            )
        })
    }) {
        return Err(Gap::Unsupported);
    }
    let name = node.field("name").ok_or(Gap::Unsupported)?;
    let qualified = format!("{namespace}{}", id(&name)?);
    let site =
        Location::file(path).with_span(Span::new(name.range().start, name.range().end), None);
    if local.insert(qualified, site).is_some() {
        return Err(Gap::Conflict);
    }
    Ok(())
}

fn affects_compilation(node: &SyntaxNode<'_>) -> bool {
    node.kind().starts_with("preproc_")
        || (node.kind() == "using_directive" && node.children().any(|c| c.kind() == "global"))
}
