#[path = "../examples/csharp_slots.rs"]
mod project;
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{
    Inventory::{Complete, Partial},
    Span,
};
use lintpile_syntax::csharp_slots::{
    analyze,
    Destination::{Owner, Referent, Snapshot},
    Report,
};
use project::{check, fixture, SOURCE};

fn inspect(source: &str, verify: impl FnOnce(Report<'_>)) {
    let t = SupportLang::CSharp.ast_grep(source);
    let report = t
        .root()
        .dfs()
        .find(|n| n.kind() == "method_declaration")
        .and_then(|method| analyze(&method, fixture));
    assert!(report.is_some(), "missing slot evidence: {source}");
    if let Some(hit) = report {
        verify(hit);
    }
}

#[test]
fn two_policies_share_one_pass_and_preserve_partial_coverage() {
    let mut count = 0;
    let out = check(SOURCE, |p| {
        count += 1;
        fixture(p)
    });
    assert_eq!(count, 6);
    assert_eq!(out.inventory, Complete);
    let text = |s: Span| &SOURCE[s.start..s.end];
    let hits: Vec<_> = out
        .diagnostics
        .iter()
        .map(|d| {
            assert!(d.fix.is_none());
            (
                d.rule_id.as_str(),
                text(d.location.span.unwrap()),
                d.related.first().map(|l| text(l.location.span.unwrap())),
            )
        })
        .collect();
    assert_eq!(
        hits,
        [
            (
                "studio/discarded-store",
                "m.vertices[i] = next",
                Some("m.vertices")
            ),
            (
                "studio/discarded-store",
                "r.sharedMaterials[0] = next",
                Some("r.sharedMaterials")
            ),
            (
                "studio/shared-edit",
                "r.sharedMaterials[0].tint = tint",
                None
            )
        ]
    );
    let partial = check(SOURCE, |p| {
        if p.member.text() == "vertices" {
            None
        } else {
            fixture(p)
        }
    });
    assert_eq!(partial.inventory, Partial);
    assert_eq!(partial.diagnostics.len(), 2);
    let absent = check(SOURCE, |_| None);
    assert_eq!(absent.inventory, Partial);
    assert_eq!(absent.diagnostics.len(), 0);
    assert_eq!(check(SOURCE, fixture).inventory, Complete);
}

#[test]
fn direct_stores_have_original_ranges_and_do_not_depend_on_spelling_alone() {
    for (ty, stmt, expected) in [
        ("Mesh", "m.vertices[i] = next", Snapshot),
        ("Buffer", "m.vertices[i] = next", Owner),
        ("Mesh", "((m).vertices)[i].x = 2", Snapshot),
        ("Mesh", "(m.vertices)[0]--", Snapshot),
        ("Mesh", "++m.vertices[0]", Snapshot),
        (
            "Renderer",
            "m.sharedMaterials[0] = new Item{hp=2}",
            Snapshot,
        ),
        ("Renderer", "(m.sharedMaterials[0]).hp = 2", Referent),
    ] {
        let source =
            format!("// λ\r\nclass C {{void Run({ty} m,int i,int next){{ /* λ */ {stmt}; }} }}");
        inspect(&source, |report| {
            assert_eq!(report.path.parameter.text(), format!("{ty} m"));
            let [hit] = report.stores.as_slice() else {
                panic!()
            };
            assert_eq!(&source[hit.expression.start..hit.expression.end], stmt);
            assert!(hit.direct);
            assert_eq!(hit.destination, expected);
            assert_eq!(hit.reaches, expected != Snapshot);
        });
    }
}

#[test]
fn getters_are_fresh_locals_alias_and_setters_copy_in_at_that_statement() {
    let source =
        "class C{void Run(Mesh m){var first=m.vertices;var saved=m.vertices;var alias=first;
        alias[0]=1;m.vertices=first;first[0]=2;m.vertices=saved;saved[0]=3;}}";
    inspect(source, |r| {
        let [one, two, three] = r.stores.as_slice() else {
            panic!()
        };
        assert_eq!(one.getter, two.getter);
        assert_ne!(one.getter, three.getter);
        assert!(r.stores.iter().all(|s| !s.direct && !s.reaches));
        let sites: Vec<_> = r
            .path
            .setters
            .iter()
            .map(|s| &source[s.start..s.end])
            .collect();
        assert_eq!(sites, ["m.vertices=first", "m.vertices=saved"]);
    });
    inspect(&source.replace("m.vertices=saved;", ""), |r| {
        assert_eq!(
            r.stores.iter().map(|s| s.reaches).collect::<Vec<_>>(),
            [true, false, false]
        );
    });
    inspect(
        &source.replace("m.vertices=saved;", "m.vertices=alias;"),
        |r| {
            assert_eq!(
                r.stores.iter().map(|s| s.reaches).collect::<Vec<_>>(),
                [false, true, false]
            );
        },
    );
}

#[test]
fn no_partial_method_or_unconfirmed_api_is_a_finding() {
    for body in [
        "m.vertices[0]=2; Unknown();",
        "m.vertices[0]=2; m.vertices[1]=2;",
        "m.vertices[0]=2; other.vertices[0]=2;",
        "if(true) m.vertices[0]=2;",
        "m.vertices[0,1]=2;",
        "m.vertices[Read()]=2;",
        "m.vertices[0]+=1;",
        "var a=m.vertices; Escape(a); a[0]=2;",
        "m.vertices[0]=m.vertices[1];",
        "ref var a=ref m.vertices[0]; a=2;",
        "m.vertices[0]=new Item{hp=i=2};",
        "m.main.hp=2;",
        "m.vertices[0].x=1;m.vertices[0].y=2;",
        "m.vertices[0].x=1;m.vertices[0]=2;",
        "m.vertices[0] = 1; m.vertices[0]--;",
        "m.vertices[0] = 2;\n#if B\nm.vertices[0]=1;\n#endif\n",
        "m.vertices[0] = ;",
    ] {
        let src = format!("class C{{void F(Mesh m,Mesh other,int i){{{body}}}}}");
        let out = check(&src, fixture);
        assert_eq!(out.inventory, Partial, "{body}");
        assert_eq!(out.diagnostics.len(), 0, "{body}");
    }
    for arg in [
        "RefStore m",
        "Other m",
        "ref Mesh m",
        "dynamic m",
        "Mesh @m",
    ] {
        let src = format!("class C{{void F({arg}){{m.vertices[0]=2;}}}}");
        assert_eq!(check(&src, fixture).diagnostics.len(), 0, "{arg}");
    }
}

#[test]
fn neither_live_setters_nor_an_unbounded_suffix_are_silent_successes() {
    for body in [
        "var a=m.vertices;a[0]=2;m.vertices=a;".to_owned(),
        "m.vertices[0]=2;".repeat(500),
    ] {
        let src = format!("class C{{void F(Buffer m){{{body}}}}}");
        let out = check(&src, fixture);
        assert_eq!(out.inventory, Partial);
        assert_eq!(out.diagnostics.len(), 0);
    }
}
