use std::collections::BTreeMap;

use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_syntax::cpp_targets::{
    literal,
    members::{
        Access::{self, Const, Mutable},
        Members, Receiver,
    },
    Gap, Rank,
};

#[test]
fn same_storage_different_lookup() {
    let src = "struct Base {constexpr int warm(int) const{return 1;}};
        struct Hidden: Base {constexpr int warm(double) const{return 2;}};
        struct Shown: Base {using Base::warm; constexpr int warm(double) const{return 2;}};
        struct Cache {constexpr int read(int){return 4;} constexpr int read(int) const{return 5;}};
        constexpr int observe(){Hidden h; Shown s; const Base& b=h; Cache c; const Cache& same=c;
        return h.warm(1)*10000+s.warm(1)*1000+b.warm(1)*100+c.read(1)*10+same.read(1);}";
    let tree = SupportLang::Cpp.ast_grep(src);
    let index = Members::new(BTreeMap::from([("unit", Some(tree.root()))])).unwrap();
    let sites: Vec<_> = tree
        .root()
        .dfs()
        .filter(|n| n.kind() == "call_expression")
        .collect();
    let cases = [
        ("Hidden", Mutable, "h", 2, Const),
        ("Shown", Mutable, "s", 1, Const),
        ("Base", Const, "b", 1, Const),
        ("Cache", Mutable, "c", 4, Mutable),
        ("Cache", Const, "same", 5, Const),
    ];
    assert_eq!(sites.len(), cases.len());
    for (site, (class, access, object, id, method)) in sites.iter().zip(cases) {
        let hit = index
            .resolve("unit", site, Receiver { class, access }, literal)
            .unwrap();
        assert_eq!(&src[hit.receiver.range()], object);
        assert_eq!((hit.access, hit.method_access), (access, method));
        assert_eq!(
            hit.arguments[0].rank,
            if id == 2 {
                Rank::Conversion
            } else {
                Rank::Exact
            }
        );
        assert_eq!(
            hit.definition.node.field("body").unwrap().text(),
            format!("{{return {id};}}")
        );
        assert_eq!(hit.lookup.len(), if object == "s" { 2 } else { 1 });
        assert_eq!(
            hit.lookup[0]
                .using
                .as_ref()
                .map(lintpile_syntax::SyntaxNode::text),
            (object == "s").then_some("using Base::warm;".into())
        );
    }
}

fn selected(src: &str, access: Access) -> Result<String, Gap> {
    let tree = SupportLang::Cpp.ast_grep(src);
    let index = Members::new(BTreeMap::from([("test", Some(tree.root()))]))?;
    let call = tree
        .root()
        .dfs()
        .find(|n| n.kind() == "call_expression")
        .ok_or(Gap::Unsupported)?;
    let hit = index.resolve("test", &call, Receiver { class: "D", access }, literal)?;
    Ok(hit.definition.node.text().into_owned())
}

fn choose(defs: &str, access: Access) -> Result<String, Gap> {
    let cv = if access == Const { "const " } else { "" };
    selected(&format!("{defs} void query({cv}D& d){{d.f(1);}}"), access)
}

#[test]
fn hiding_precedes_arity_and_qualification_and_never_retries() {
    let base = "struct B { void f(int) const{} };";
    for hidden in ["void f(){}", "void f(int){}"] {
        let query = |import| choose(&format!("{base} struct D:B{{ {import} {hidden} }};"), Const);
        assert_eq!(query(""), Err(Gap::NoViableDeclaration));
        assert_eq!(query("using B::f;"), Ok("void f(int) const{}".into()));
    }
    assert_eq!(
        choose(
            &format!("{base} struct D:B{{ using B::f; void f(int) const; }};"),
            Const
        ),
        Err(Gap::MissingDefinition)
    );
    assert_eq!(
        choose(
            &format!("{base} struct D:B{{using B::f; void f(int) const{{return;}}}};"),
            Const
        ),
        Ok("void f(int) const{return;}".into())
    );
}

#[test]
fn unrelated_fields_are_harmless_but_a_field_can_hide_a_method() {
    let base = "class B { int size; public: void f(int n){size=n;} };";
    assert_eq!(
        choose(&format!("{base} struct D:B{{int count;}};"), Mutable),
        Ok("void f(int n){size=n;}".into())
    );
    assert_eq!(
        choose(&format!("{base} struct D:B{{int f;}};"), Mutable),
        Err(Gap::NoViableDeclaration)
    );
}

#[test]
fn object_conversion_can_oppose_argument_conversion() {
    let src = "struct B { void f(int) const{} }; struct D:B { using B::f; void f(double){} };";
    assert_eq!(choose(src, Mutable), Err(Gap::AmbiguousCall));
    assert_eq!(choose(src, Const), Ok("void f(int) const{}".into()));
}

#[test]
fn class_path_and_out_of_line_definition_keep_their_sources() {
    let header = "/* λ */ class B { public: void f(int) const; };\r\nstruct Mid:B { using B::f; void f(){} }; class D:public Mid {};";
    let implementation = "void B::f(int n) const {}";
    let h = SupportLang::Cpp.ast_grep(header);
    let b = SupportLang::Cpp.ast_grep(implementation);
    let q = SupportLang::Cpp.ast_grep("void q(D& d){d.f(1);}");
    let call = q
        .root()
        .dfs()
        .find(|n| n.kind() == "call_expression")
        .unwrap();
    let mut inputs = BTreeMap::from([
        ("a.cpp", Some(b.root())),
        ("b.hpp", Some(h.root())),
        ("q.cpp", Some(q.root())),
    ]);
    let index = Members::new(inputs.clone()).unwrap();
    let run = |n: &_| {
        index.resolve(
            "q.cpp",
            n,
            Receiver {
                class: "D",
                access: Mutable,
            },
            literal,
        )
    };
    for _ in 0..2 {
        let hit = run(&call).unwrap();
        assert_eq!(hit.call.unit, "q.cpp");
        assert_eq!(hit.declaration.unit, "b.hpp");
        assert_eq!(&header[hit.declaration.node.range()], "void f(int) const;");
        assert_eq!(hit.definition.unit, "a.cpp");
        assert_eq!(&implementation[hit.definition.node.range()], implementation);
        let names: Vec<_> = hit
            .lookup
            .iter()
            .map(|step| step.class.node.field("name").unwrap().text().into_owned())
            .collect();
        assert_eq!(names, ["D", "Mid", "B"]);
        assert_eq!(
            &header[hit.lookup[1].using.as_ref().unwrap().range()],
            "using B::f;"
        );
    }
    let stale = SupportLang::Cpp.ast_grep("void q(D& d){d.f(1);}");
    assert!(matches!(
        run(&stale
            .root()
            .dfs()
            .find(|n| n.kind() == "call_expression")
            .unwrap()),
        Err(Gap::Unsupported)
    ));
    inputs.insert("extra", None);
    assert!(matches!(
        Members::new(inputs.clone()),
        Err(Gap::IncompleteTarget)
    ));
    inputs.insert("extra", Some(b.root()));
    assert!(matches!(
        Members::new(inputs),
        Err(Gap::MultipleDefinitions)
    ));
}

#[test]
fn missing_or_virtual_ancestors_prevent_a_body_even_behind_a_local_match() {
    for src in [
        "struct B; struct D:B{void f(int){}};",
        "struct B{void f(int){}};struct D;",
    ] {
        assert_eq!(choose(src, Mutable), Err(Gap::IncompleteTarget));
    }
    for src in [
        "struct D{virtual void f(int){}}; struct E:D{void f(int){}};",
        "struct B{virtual void f(int);};struct D:B{void f(int){}};",
        "struct D:D{void f(int){}};",
        "struct B{};struct D:virtual B{void f(int){}};",
        "struct D{void f(int){}; void f( ;};",
    ] {
        assert_eq!(choose(src, Mutable), Err(Gap::Unsupported), "{src}");
    }
}

#[test]
fn unsupported_member_forms_never_reveal_a_hidden_base_match() {
    for item in [
        "void f(int=1);",
        "void f(int) &;",
        "static void f(int);",
        "void f(int) = delete;",
        "void f(int&);",
        "template<class T> void f(T);",
        "private: void f(int);",
        "using Else::f;",
    ] {
        let src = format!("struct B{{void f(int){{}}}}; struct D:B{{{item}}};");
        assert_eq!(choose(&src, Mutable), Err(Gap::Unsupported), "{item}");
    }
    for base in ["private B", "protected B", "B,C"] {
        assert_eq!(
            choose(
                &format!("struct B{{void f(int){{}}}};struct C{{}};struct D:{base}{{}};"),
                Mutable
            ),
            Err(Gap::Unsupported)
        );
    }
    for expr in ["d->f(1)", "d.D::f(1)", "d.f(value)", "d.f(1u)", "(*d).f(1)"] {
        assert_eq!(
            selected(
                &format!("struct D{{void f(int){{}}}};void g(){{{expr};}}"),
                Mutable
            ),
            Err(Gap::Unsupported),
            "{expr}"
        );
    }
}

proptest::proptest! {
    #[test]
    fn member_evidence_uses_original_byte_boundaries(input in "(?s).{0,100}") {
        let src=format!("struct D {{ {input} void f(int){{}} }}; void g(D& d){{ d.f(1); }}");
        let tree=SupportLang::Cpp.ast_grep(&src);
        if let Ok(index)=Members::new(BTreeMap::from([("u",Some(tree.root()))])) {
            for n in tree.root().dfs().filter(|n|n.kind()=="call_expression") {
                if let Ok(hit)=index.resolve("u",&n,Receiver{class:"D",access:Mutable},literal) {
                    for node in [hit.receiver,hit.declaration.node,hit.definition.node] {
                        assert_eq!(&src[node.range()],node.text());
                    }
                }
            }
        }
    }
}
