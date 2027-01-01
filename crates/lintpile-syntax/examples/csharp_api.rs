//! Closed project fixture, not an SDK inventory or an editor execution claim.
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{Inventory, LintpileConfig, Location};
use lintpile_syntax::{
    csharp_api::{
        compilation::{Compilation, References, Sources, VisibleTypes},
        Catalog, Fact, File, Gap, Identity, Property, Role, Target,
    },
    csharp_slots::{self, Contract, Elements, Getter, Path},
    SyntaxNode,
};
use lintpile_test_support::workspace;

pub const UNITY: Target<'static> = Target {
    api: "Unity",
    version: "6000.1.17f1",
};
const MESH: Identity<'static> = Identity {
    assembly: "UnityEngine.CoreModule",
    qualified: "UnityEngine.Mesh",
};
const RENDERER: Identity<'static> = Identity {
    assembly: MESH.assembly,
    qualified: "UnityEngine.Renderer",
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Snapshot(Elements),
    CopyIn,
    MayInstantiate,
    Assign,
}

// In this fixture the assembly names uniquely identify pinned references.
// Setter copy-in is an explicit project assumption. Verify it independently.
pub fn catalog() -> Catalog<'static, Effect> {
    let property = |owner, name, page, get, set| {
        let site = Location::file(page);
        Property {
            owner,
            name,
            get: Some(Fact {
                effect: get,
                site: site.clone(),
            }),
            set: Some(Fact { effect: set, site }),
        }
    };
    Catalog {
        target: UNITY,
        properties: vec![
            property(
                MESH,
                "vertices",
                "Mesh-vertices.html",
                Effect::Snapshot(Elements::Inline),
                Effect::CopyIn,
            ),
            property(
                RENDERER,
                "sharedMaterials",
                "Renderer-sharedMaterials.html",
                Effect::Snapshot(Elements::References),
                Effect::CopyIn,
            ),
            property(
                RENDERER,
                "material",
                "Renderer-material.html",
                Effect::MayInstantiate,
                Effect::Assign,
            ),
        ],
    }
}

// The build supplies visible reference types, not just types with contracts.
pub fn references() -> Vec<(Identity<'static>, Location)> {
    [
        MESH,
        RENDERER,
        Identity {
            assembly: MESH.assembly,
            qualified: "UnityEngine.Color",
        },
        Identity {
            assembly: MESH.assembly,
            qualified: "UnityEngine.Vector3",
        },
        Identity {
            assembly: MESH.assembly,
            qualified: "UnityEngine.Material",
        },
    ]
    .map(|ty| (ty, Location::file(ty.assembly)))
    .to_vec()
}

pub fn slot<'t>(file: &File<'_, 't, Effect>, path: &Path<'t>) -> Option<Contract> {
    let hit = file.resolve(&path.member.parent()?).ok()?;
    let Effect::Snapshot(elements) = hit.fact.effect else {
        return None;
    };
    if hit.role != Role::Get {
        return None;
    }
    if !path.setters.is_empty()
        && !hit
            .property
            .set
            .as_ref()
            .is_some_and(|s| s.effect == Effect::CopyIn)
    {
        return None;
    }
    Some(Contract {
        getter: Getter::Snapshot,
        elements,
    })
}

pub fn review_getter<'t>(
    file: &File<'_, 't, Effect>,
    access: &SyntaxNode<'t>,
) -> Result<bool, Gap> {
    let hit = file.resolve(access)?;
    Ok(hit.role == Role::Get && hit.fact.effect == Effect::MayInstantiate)
}

pub const SOURCE: &str = "using UnityEngine;
using Geo = global::UnityEngine.Mesh;
class Paint {
    void Edit(Geo m, int i, Vector3 next) { m.vertices[i]=next; }
    void Set(Renderer r, Material m) { r.material=m; }
    void Tint(Renderer r, Color c) { r.material.color=c; }
}";

pub fn run() -> Result<(), Gap> {
    let tree = SupportLang::CSharp.ast_grep(SOURCE);
    let root = tree.root();
    let api = catalog();
    let compilation = Compilation {
        target: UNITY,
        assembly: "Game",
        revision: "paint-1",
    };
    let ws = workspace([
        ("Paint.cs", SOURCE.as_bytes().to_vec()),
        (
            "Studio.cs",
            b"namespace Studio { public class Mesh {} }".to_vec(),
        ),
    ]);
    let refs = references();
    let types = VisibleTypes::collect(
        &ws,
        &LintpileConfig::default(),
        Sources {
            compilation,
            inventory: Inventory::Complete,
            paths: &["Paint.cs", "Studio.cs"],
        },
        References {
            compilation,
            inventory: Inventory::Complete,
            types: &refs,
        },
    )?;
    let surface = types.surface(&api)?;
    let file = surface.bind("Paint.cs", &root)?;
    let method = root
        .dfs()
        .find(|n| n.kind() == "method_declaration")
        .ok_or(Gap::Unsupported)?;
    let edits =
        csharp_slots::analyze(&method, |path| slot(&file, path)).ok_or(Gap::MissingContract)?;
    assert!(!edits.stores[0].reaches);
    let reviews = root
        .dfs()
        .filter(|n| {
            n.kind() == "member_access_expression"
                && n.field("expression")
                    .is_some_and(|base| base.kind() == "identifier")
        })
        .map(|n| review_getter(&file, &n))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(reviews, [false, false, true]);
    Ok(())
}

#[cfg(not(test))]
fn main() -> Result<(), Gap> {
    run()
}
