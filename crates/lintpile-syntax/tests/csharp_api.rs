#[path = "../examples/csharp_api.rs"]
mod project;
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{
    Inventory::{Complete, Partial},
    Location,
};
use lintpile_syntax::{
    csharp_api::{Gap, Identity, Role, Surface, Target},
    csharp_slots::{self, Destination},
    SyntaxNode,
};
use project::{catalog, review_getter, slot, Effect, UNITY};

// Low-level Surface controls supply a closed inventory directly.
fn visible() -> Vec<(Identity<'static>, Location)> {
    let mut types = project::references();
    types.push((
        Identity {
            assembly: "Game",
            qualified: "Studio.Mesh",
        },
        Location::file("Game"),
    ));
    types
}

fn accesses<'t>(root: &SyntaxNode<'t>) -> Vec<SyntaxNode<'t>> {
    root.dfs()
        .filter(|n| {
            n.kind() == "member_access_expression"
                && n.field("expression")
                    .is_some_and(|e| e.kind() == "identifier")
        })
        .collect()
}

#[test]
fn one_catalog_supplies_independent_policies_and_locations() {
    project::run().unwrap();
    let src = "// λ\r\nusing UnityEngine; using Geo = global::UnityEngine.Mesh;
        class C{void F(Geo m,Vector3 p){m.vertices[0]=p;}}";
    let tree = SupportLang::CSharp.ast_grep(src);
    let root = tree.root();
    let api = catalog();
    let surface = Surface::new(UNITY, Complete, visible(), &api).unwrap();
    let file = surface.bind("p.cs", &root).unwrap();
    let hit = file.resolve(&accesses(&root)[0]).unwrap();
    assert_eq!(hit.target, UNITY);
    assert_eq!(hit.access.text(), "m.vertices");
    assert_eq!(hit.parameter.text(), "Geo m");
    assert_eq!(hit.property.owner.qualified, "UnityEngine.Mesh");
    assert_eq!(hit.declaration.path, "UnityEngine.CoreModule");
    assert_eq!(hit.fact.site.path, "Mesh-vertices.html");
    let using = hit.import.unwrap();
    assert_eq!(using.path, "p.cs");
    let span = using.span.unwrap();
    assert_eq!(
        &src[span.start..span.end],
        "using Geo = global::UnityEngine.Mesh;"
    );
    let other = SupportLang::CSharp.ast_grep(src);
    assert_eq!(
        file.resolve(&accesses(&other.root())[0]).err(),
        Some(Gap::Unsupported)
    );
}

#[test]
fn resolve_the_type_before_looking_for_a_known_effect() {
    for (imports, ty, want) in [
        ("using UnityEngine;", "Mesh", Ok(Role::Get)),
        (
            "using Studio; using Mesh = UnityEngine.Mesh;",
            "Mesh",
            Ok(Role::Get),
        ),
        (
            "using UnityEngine; using Mesh=Studio.Mesh;",
            "Mesh",
            Err(Gap::MissingContract),
        ),
        (
            "using UnityEngine; using Studio;",
            "Mesh",
            Err(Gap::Conflict),
        ),
        (
            "using UnityEngine; using Studio;",
            "global::UnityEngine.Mesh",
            Ok(Role::Get),
        ),
        (
            "using UnityEngine; using Mesh=Missing.Type;",
            "Mesh",
            Err(Gap::MissingType),
        ),
        (
            "using UnityEngine = Studio;",
            "UnityEngine.Mesh",
            Err(Gap::Conflict),
        ),
        (
            "using UnityEngine = Studio;",
            "global::UnityEngine.Mesh",
            Ok(Role::Get),
        ),
        ("", "Mesh", Err(Gap::MissingType)),
        ("", "UnityEngine.Mesh", Ok(Role::Get)),
    ] {
        let src = format!(
            "{imports} class C{{void Run({ty} m,int i,Point next){{m.vertices[i]=next;}}}}"
        );
        let tree = SupportLang::CSharp.ast_grep(src);
        let root = tree.root();
        let api = catalog();
        let surface = Surface::new(UNITY, Complete, visible(), &api).unwrap();
        let file = surface.bind("c.cs", &root).unwrap();
        let result = file.resolve(&accesses(&root)[0]);
        assert_eq!(result.map(|h| h.role), want, "{imports} {ty}");
        let method = root
            .dfs()
            .find(|n| n.kind() == "method_declaration")
            .unwrap();
        let writes = csharp_slots::analyze(&method, |p| slot(&file, p));
        assert_eq!(writes.is_some(), want.is_ok());
        if let Some(report) = writes {
            assert_eq!(report.stores[0].destination, Destination::Snapshot);
            assert!(!report.stores[0].reaches);
        }
    }
}

#[test]
fn exact_target_complete_visibility_and_unique_assembly_are_required() {
    let tree =
        SupportLang::CSharp.ast_grep("using UnityEngine;class C{void F(Mesh m){_=m.vertices;}}");
    let root = tree.root();
    let api = catalog();
    let access = &accesses(&root)[0];
    for version in ["", "6000.1", "6000.1.17b1", "6000.1.17f2", "6000.1.18f1"] {
        let result = Surface::new(Target { version, ..UNITY }, Complete, visible(), &api);
        assert_eq!(result.err(), Some(Gap::Target));
    }
    assert_eq!(
        Surface::new(UNITY, Partial, visible(), &api).err(),
        Some(Gap::Partial)
    );
    let extra = |qualified| {
        (
            Identity {
                assembly: "Different",
                qualified,
            },
            Location::file("other"),
        )
    };
    for (shadow, want) in [
        ("Mesh", Gap::MissingContract),
        ("UnityEngine.Mesh", Gap::Conflict),
    ] {
        let mut active = visible();
        active.push(extra(shadow));
        let surface = Surface::new(UNITY, Complete, active, &api).unwrap();
        let file = surface.bind("c.cs", &root).unwrap();
        assert_eq!(file.resolve(access).err(), Some(want));
    }
    let replacement = Surface::new(UNITY, Complete, [extra("UnityEngine.Mesh")], &api).unwrap();
    assert_eq!(
        replacement
            .bind("c.cs", &root)
            .unwrap()
            .resolve(access)
            .err(),
        Some(Gap::MissingContract)
    );
    let mut duplicate = catalog();
    duplicate.properties.extend(catalog().properties);
    assert_eq!(
        Surface::new(UNITY, Complete, visible(), &duplicate).err(),
        Some(Gap::Conflict)
    );
}

#[test]
fn the_assignment_target_is_not_everything_on_its_left() {
    let tree = SupportLang::CSharp.ast_grep(
        "using UnityEngine; class C{void Run(Renderer r, Material m,Color tint){
        r.material=r.material; r.material.color=tint; (r.material=m).color=tint;
        _=nameof(r.material); r.material??=m; System.Func<Material> later=()=>r.material;
    }}",
    );
    let root = tree.root();
    let api = catalog();
    let surface = Surface::new(UNITY, Complete, visible(), &api).unwrap();
    let file = surface.bind("c.cs", &root).unwrap();
    let results: Vec<_> = accesses(&root)
        .iter()
        .map(|n| review_getter(&file, n))
        .collect();
    assert_eq!(
        results,
        [
            Ok(false),
            Ok(true),
            Ok(true),
            Ok(false),
            Err(Gap::Unsupported),
            Err(Gap::Unsupported),
            Err(Gap::Unsupported)
        ]
    );
}

#[test]
fn no_getter_evidence_substitutes_for_a_missing_or_different_setter() {
    let tree = SupportLang::CSharp.ast_grep(
        "using UnityEngine;
        class C{void F(Mesh m,Vector3 p){var a=m.vertices;a[0]=p;m.vertices=a;}}",
    );
    let root = tree.root();
    let method = root
        .dfs()
        .find(|n| n.kind() == "method_declaration")
        .unwrap();
    for (mode, expected) in [
        (None, None),
        (Some(Effect::Assign), None),
        (Some(Effect::CopyIn), Some(true)),
    ] {
        let mut api = catalog();
        let setter = &mut api.properties[0].set;
        if let Some(effect) = mode {
            setter.as_mut().unwrap().effect = effect;
        } else {
            *setter = None;
        }
        let surface = Surface::new(UNITY, Complete, visible(), &api).unwrap();
        let file = surface.bind("c.cs", &root).unwrap();
        let got = csharp_slots::analyze(&method, |p| slot(&file, p));
        assert_eq!(got.map(|r| r.stores[0].reaches), expected);
        if mode.is_none() {
            assert_eq!(
                file.resolve(&accesses(&root)[1]).err(),
                Some(Gap::MissingContract)
            );
        }
    }
}

#[test]
fn unsupported_scopes_cannot_inherit_an_imported_identity() {
    let api = catalog();
    for source in [
        "using UnityEngine;class Mesh{void F(Mesh m){_=m.vertices;}}",
        "using UnityEngine;class C<Mesh>{void F(Mesh m){_=m.vertices;}}",
        "using UnityEngine;class C{void F<Mesh>(Mesh m){_=m.vertices;}}",
        "using UnityEngine;class C{void F(ref Mesh m){_=m.vertices;}}",
        "using UnityEngine;partial class C{void F(Mesh m){_=m.vertices;}}",
        "using UnityEngine;class C:Other{void F(Mesh m){_=m.vertices;}}",
        "using UnityEngine;class C{class Mesh{}void F(Mesh m){_=m.vertices;}}",
        "using UnityEngine;class C{void F(Mesh m){_=m.vertices;",
        "using UnityEngine;\n#if EDITOR\nusing Studio;\n#endif\nclass C{void F(Mesh m){_=m.vertices;}}",
        "using UnityEngine;using static Studio.Util;class C{void F(Mesh m){_=m.vertices;}}",
        "global using UnityEngine;class C{void F(Mesh m){_=m.vertices;}}",
    ] {
        let tree = SupportLang::CSharp.ast_grep(source);
        let root = tree.root();
        let surface = Surface::new(UNITY, Complete, visible(), &api).unwrap();
        if let Ok(file) = surface.bind("c.cs", &root) {
            assert!(file.resolve(&accesses(&root)[0]).is_err(), "{source}");
        }
    }
}

proptest::proptest! {
    #[test]
    fn imports_are_file_local_and_keep_original_bytes(input in "(?s).{0,80}") {
        let api=catalog();
        let surface=Surface::new(UNITY,Complete,visible(),&api).unwrap();
        for ns in ["UnityEngine","Studio","UnityEngine"] {
            let src=format!("/*{input}*/ using {ns}; class C{{void F(Mesh m){{_=m.vertices;}}}}");
            let tree=SupportLang::CSharp.ast_grep(&src);
            let root=tree.root();
            let Ok(file)=surface.bind("c.cs",&root) else{continue};
            for access in accesses(&root){
                let result=file.resolve(&access);
                if !input.contains("*/"){assert_eq!(result.is_ok(),ns=="UnityEngine");}
                if let Ok(hit)=result{
                    assert_eq!(&src[hit.access.range()],hit.access.text());
                    if let Some(site)=hit.import {
                        let span=site.span.unwrap();
                        assert!(src[span.start..span.end].starts_with("using"));
                    }
                }
            }
        }
    }
}
