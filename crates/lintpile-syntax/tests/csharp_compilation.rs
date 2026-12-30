use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{
    Inventory::{Complete, Partial},
    LintpileConfig, Location, Span,
};
use lintpile_syntax::csharp_api::{
    compilation::{Compilation, References, Sources, VisibleTypes},
    Catalog, Fact, Gap, Identity, Property, Target,
};
use lintpile_test_support::workspace;

const CLIENT: Compilation<'static> = Compilation {
    target: Target {
        api: "Demo",
        version: "1",
    },
    assembly: "Client",
    revision: "build-1",
};
const CALLER: &str = "using Demo;class C { void F(Mesh m,int i){ m.slots[0]=1; var o=new Mesh(); Mesh.Assert(++i>0); } }";
const LOCAL: &str = "// café\r\nnamespace Demo { internal class Mesh {} }";
const PATHS: &[&str] = &["Call.cs", "Other.cs"];

fn mesh(assembly: &str) -> Identity<'_> {
    Identity {
        assembly,
        qualified: "Demo.Mesh",
    }
}
fn reference(assembly: &str) -> (Identity<'_>, Location) {
    (mesh(assembly), Location::file(assembly))
}

fn query(
    compilation: Compilation<'_>,
    caller: &str,
    other: Option<&str>,
    paths: &[&str],
    refs: &[(Identity<'_>, Location)],
    facts: &[&str],
) -> Result<(String, Location), Gap> {
    let ws = workspace(
        [("Call.cs", caller.as_bytes().to_vec())]
            .into_iter()
            .chain(other.map(|s| ("Other.cs", s.as_bytes().to_vec()))),
    );
    let types = VisibleTypes::collect(
        &ws,
        &LintpileConfig::default(),
        Sources {
            compilation,
            inventory: Complete,
            paths,
        },
        References {
            compilation,
            inventory: Complete,
            types: refs,
        },
    )?;
    let catalog = Catalog {
        target: CLIENT.target,
        properties: facts
            .iter()
            .map(|assembly| Property {
                owner: mesh(assembly),
                name: "slots",
                get: Some(Fact {
                    effect: (),
                    site: Location::file("facts"),
                }),
                set: None,
            })
            .collect(),
    };
    let surface = types.surface(&catalog)?;
    let tree = SupportLang::CSharp.ast_grep(caller);
    let root = tree.root();
    let file = surface.bind("Call.cs", &root)?;
    let access = root
        .dfs()
        .find(|n| n.kind() == "member_access_expression" && n.text() == "m.slots")
        .ok_or(Gap::Unsupported)?;
    let read = || {
        file.resolve(&access).map(|hit| {
            (
                hit.property.owner.assembly.to_owned(),
                hit.declaration.clone(),
            )
        })
    };
    let result = read();
    assert_eq!(read(), result);
    result
}

#[test]
fn roslyn_source_precedence_and_reference_conflicts() {
    let offset = LOCAL.find("Mesh").expect("declaration fixture");
    let client = Location::file("Other.cs").with_span(Span::new(offset, offset + 4), None);
    for caller in [
        CALLER,
        &CALLER.replace("using Demo;", "using Mesh=global::Demo.Mesh;"),
    ] {
        for mask in 0..8 {
            let mut refs = vec![];
            if mask & 1 != 0 {
                refs.push(reference("Engine"));
            }
            if mask & 2 != 0 {
                refs.push(reference("Rival"));
            }
            let other = if mask & 4 != 0 { LOCAL } else { "" };
            // Same 32 consumer compilations as the independent compiler probe in #1294.
            let expected = match mask {
                0 => Err(Gap::MissingType),
                1 => Ok(("Engine".into(), Location::file("Engine"))),
                2 => Ok(("Rival".into(), Location::file("Rival"))),
                3 => Err(Gap::Conflict),
                _ => Ok(("Client".into(), client.clone())),
            };
            let mut paths = PATHS.to_vec();
            for _ in 0..2 {
                assert_eq!(
                    query(
                        CLIENT,
                        caller,
                        Some(other),
                        &paths,
                        &refs,
                        &["Engine", "Rival", "Client"]
                    ),
                    expected,
                    "{caller} mask {mask}"
                );
                refs.reverse();
                paths.reverse();
            }
        }
    }
}

#[test]
fn rebuild_for_membership_visibility_and_edits_without_changing_the_caller() {
    let refs = [reference("Engine"), reference("Rival")];
    let run = |assembly, revision, other, paths, count| {
        query(
            Compilation {
                assembly,
                revision,
                ..CLIENT
            },
            CALLER,
            other,
            paths,
            &refs[..count],
            &["Engine"],
        )
    };
    let engine = Ok(("Engine".into(), Location::file("Engine")));
    assert_eq!(run("Client", "1", None, &PATHS[..1], 1), engine);
    for source in ["class Mesh {}", LOCAL, "namespace Demo; struct Mesh {}"] {
        assert_eq!(
            run("Client", "2", Some(source), PATHS, 1),
            Err(Gap::MissingContract)
        );
        assert_eq!(run("Client", "3", None, PATHS, 1), Err(Gap::Partial));
        assert_eq!(
            run("Client", "4", Some(source), PATHS, 1),
            Err(Gap::MissingContract)
        );
        assert_eq!(run("Client", "5", Some(source), &PATHS[..1], 1), engine);
    }
    assert_eq!(run("Editor", "1", None, &PATHS[..1], 2), Err(Gap::Conflict));
    assert_eq!(
        run("Editor", "2", Some(LOCAL), PATHS, 2),
        Err(Gap::MissingContract)
    );
    assert_eq!(run("Editor", "3", None, PATHS, 2), Err(Gap::Partial));
    assert_eq!(run("Editor", "4", None, &PATHS[..1], 2), Err(Gap::Conflict));
}

#[test]
fn incomplete_or_unsupported_sources_do_not_disappear() {
    for (other, want) in [
        ("#if DEBUG\nclass Mesh {}\n#endif", Gap::Unsupported),
        ("file class Mesh {}", Gap::Unsupported),
        ("class Mesh<T> {}", Gap::Unsupported),
        ("class Outer { class Mesh {} }", Gap::Unsupported),
        ("partial class Mesh {}", Gap::Unsupported),
        ("global using Demo;", Gap::Unsupported),
        ("class Mesh {", Gap::Unsupported),
        ("class C {}", Gap::Conflict),
        ("\0", Gap::Partial),
    ] {
        assert_eq!(
            query(
                CLIENT,
                CALLER,
                Some(other),
                PATHS,
                &[reference("Engine")],
                &["Engine"]
            ),
            Err(want),
            "{other}"
        );
    }
}

#[test]
fn declarations_require_complete_matching_inputs() {
    let mut ws = workspace([("Call.cs", CALLER.as_bytes().to_vec())]);
    let check = |ws: &lintpile_core::WorkspaceContext, compilation, source, inventory, paths| {
        VisibleTypes::collect(
            ws,
            &LintpileConfig::default(),
            Sources {
                compilation: CLIENT,
                inventory: source,
                paths,
            },
            References {
                compilation,
                inventory,
                types: &[],
            },
        )
        .err()
    };
    for stale in [
        Compilation {
            revision: "old",
            ..CLIENT
        },
        Compilation {
            assembly: "Other",
            ..CLIENT
        },
        Compilation {
            target: Target {
                api: "Demo",
                version: "0",
            },
            ..CLIENT
        },
    ] {
        assert_eq!(
            check(&ws, stale, Complete, Complete, &PATHS[..1]),
            Some(Gap::Target)
        );
    }
    for (a, b) in [(Partial, Complete), (Complete, Partial)] {
        assert_eq!(check(&ws, CLIENT, a, b, &PATHS[..1]), Some(Gap::Partial));
    }
    assert_eq!(
        check(&ws, CLIENT, Complete, Complete, &["../Call.cs"]),
        Some(Gap::Unsupported)
    );
    assert_eq!(
        check(&ws, CLIENT, Complete, Complete, &["Call.cs", "Call.cs"]),
        Some(Gap::Conflict)
    );
    // A duplicate outside the manifest cannot invalidate a unique active file.
    // Once active, it takes precedence over a missing earlier path in either order.
    let mut extra = workspace([("Other.cs", vec![])]).files.remove(0);
    ws.files.push(extra.clone());
    extra.metadata.is_symlink = true;
    ws.files.push(extra);
    for _ in 0..2 {
        assert_eq!(check(&ws, CLIENT, Complete, Complete, &PATHS[..1]), None);
        assert_eq!(
            check(&ws, CLIENT, Complete, Complete, &["Absent.cs", "Other.cs"]),
            Some(Gap::Conflict)
        );
        ws.files.reverse();
    }
    ws.files[0].metadata.is_symlink = true;
    assert_eq!(
        check(&ws, CLIENT, Complete, Complete, &PATHS[..1]),
        Some(Gap::Partial)
    );
}

proptest::proptest! {
    #[test]
    fn declaration_sites_slice_the_original_text(input in ".{0,100}") {
        let text = format!("{input}\nnamespace Studio {{ namespace Tools {{ enum Choice {{ A }} }} }}");
        let ws = workspace([("Other.cs", text.as_bytes().to_vec())]);
        if let Ok(types) = VisibleTypes::collect(&ws, &LintpileConfig::default(),
            Sources{compilation:CLIENT, inventory:Complete, paths:&["Other.cs"]},
            References{compilation:CLIENT,inventory:Complete,types:&[]}) {
            for (ty,site) in types.declarations() {
                let span=site.span.expect("source declaration");
                proptest::prop_assert_eq!(text.get(span.start..span.end),ty.qualified.rsplit('.').next());
            }
        }
    }
}
