use std::collections::BTreeMap;

use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_syntax::{
    cpp_targets::{literal, Gap, Rank, Scalar, Target},
    SyntaxNode,
};

fn call<'t>(root: &SyntaxNode<'t>) -> Option<SyntaxNode<'t>> {
    root.dfs().find(|n| n.kind() == "call_expression")
}

#[test]
fn declarations_compete_at_the_use_not_in_the_linked_program() {
    let source = "// λ\r\nnamespace gfx { namespace io { int read(int); int read(int again); } }
        int before(){return ::gfx /* ok */ ::io::read(true);}
        namespace gfx { namespace io { int read(bool); } }
        int after(){return ::gfx::io::read(true);}";
    let bodies = "namespace gfx::io { int read(bool){return 1;} int read(int){return 2;} }
        namespace io {int read(bool){return 3;}} int read(bool){return 4;}";
    let a = SupportLang::Cpp.ast_grep(source);
    let b = SupportLang::Cpp.ast_grep(bodies);
    let target = Target::new(BTreeMap::from([
        ("a", Some(a.root())),
        ("b", Some(b.root())),
    ]))
    .unwrap();
    let checks = [
        ("int read(int);", 2, Rank::Promotion),
        ("int read(bool);", 1, Rank::Exact),
    ];
    let calls: Vec<_> = a
        .root()
        .dfs()
        .filter(|n| n.kind() == "call_expression")
        .collect();
    assert_eq!(calls.len(), 2);
    for (site, (proto, result, rank)) in calls.iter().zip(checks) {
        let binding = target.resolve("a", site, literal).unwrap();
        assert_eq!(binding.call.unit, "a");
        assert_eq!(binding.call.node.text(), &source[site.range()]);
        assert_eq!(binding.call.node.range(), site.range());
        assert_eq!(&source[binding.declaration.range()], proto);
        assert_eq!(binding.definition.unit, "b");
        assert_eq!(
            &bodies[binding.definition.node.field("body").unwrap().range()],
            format!("{{return {result};}}")
        );
        assert_eq!(binding.arguments[0].rank, rank);
        assert_eq!(&source[binding.arguments[0].expression.range()], "true");
    }
}

#[test]
fn only_the_selected_signature_can_supply_the_definition() {
    let a =
        SupportLang::Cpp.ast_grep("int f(int); int f(double){return 0;} int run(){return ::f(7);}");
    let b = SupportLang::Cpp.ast_grep("int f(int){return 1;}");
    let c = SupportLang::Cpp.ast_grep("int f(int){return 2;}");
    let site = call(&a.root()).unwrap();
    let select = |inputs: BTreeMap<_, _>| {
        Target::new(inputs)?
            .resolve("use", &site, literal)
            .map(|b| b.definition.node.text().into_owned())
    };
    let mut inputs = BTreeMap::from([("use", Some(a.root()))]);
    assert_eq!(select(inputs.clone()), Err(Gap::MissingDefinition));
    for unit in [b.root(), c.root()] {
        inputs.insert("active", Some(unit.clone()));
        assert_eq!(select(inputs.clone()).unwrap(), unit.text());
    }
    inputs.insert("extra", None);
    assert_eq!(select(inputs.clone()), Err(Gap::IncompleteTarget));
    inputs.insert("extra", Some(b.root()));
    assert_eq!(select(inputs), Err(Gap::MultipleDefinitions));
}

fn pick(src: &str) -> Result<Vec<Scalar>, Gap> {
    let t = SupportLang::Cpp.ast_grep(src);
    let target = Target::new(BTreeMap::from([("f", Some(t.root()))]))?;
    let hit = target.resolve("f", &call(&t.root()).ok_or(Gap::Unsupported)?, literal)?;
    Ok(hit.arguments.iter().map(|arg| arg.to).collect())
}

#[test]
fn require_one_signature_better_than_every_rival() {
    use Scalar::{Bool, Double, Int};
    for defs in [
        "void f(bool,int){} void f(int,bool){}",
        "void f(int,bool){} void f(bool,int){}",
    ] {
        let query = |extra: &str| pick(&format!("{defs} {extra} void run(){{::f(true,false);}}"));
        assert_eq!(query(""), Err(Gap::AmbiguousCall));
        assert_eq!(query("void f(bool,bool){}"), Ok(vec![Bool, Bool]));
    }
    assert_eq!(
        pick("void f(int){} void f(double){} void g(){::f(0.5f);}"),
        Ok(vec![Double])
    );
    assert_eq!(
        pick("void f(int){} void f(double){} void g(){::f(true);}"),
        Ok(vec![Int])
    );
    assert_eq!(
        pick("void f(bool){} void f(float){} void g(){::f(1);}"),
        Err(Gap::AmbiguousCall)
    );
    assert_eq!(
        pick("void f(int){} void g(){::f();} void f(){}"),
        Err(Gap::NoViableDeclaration)
    );
    assert_eq!(
        pick("namespace a {void f();} void a::f(){} void g(){::a::f();}"),
        Ok(vec![])
    );
}

#[test]
fn require_the_original_tree_and_resolved_argument_types() {
    let src = "void f(double){} void f(int){} void g(float x){::f(x);}";
    let a = SupportLang::Cpp.ast_grep(src);
    let copy = SupportLang::Cpp.ast_grep(src);
    let target = Target::new(BTreeMap::from([("a", Some(a.root()))])).unwrap();
    let site = call(&a.root()).unwrap();
    assert!(matches!(
        target.resolve("a", &site, literal),
        Err(Gap::Unsupported)
    ));
    let classify = |n: &SyntaxNode<'_>| (n.text() == "x").then_some(Scalar::Float);
    assert!(matches!(
        target.resolve("a", &call(&copy.root()).unwrap(), classify),
        Err(Gap::Unsupported)
    ));
    let hit = target.resolve("a", &site, classify).unwrap();
    assert_eq!(hit.arguments[0].to, Scalar::Double);
    assert_eq!(hit.arguments[0].from, Scalar::Float);
}

#[test]
fn reject_subtrees_other_grammars_and_recovered_providers() {
    let clean = SupportLang::Cpp.ast_grep("void f(int){} void g(){::f(1);}");
    let bad = SupportLang::Cpp.ast_grep("void f(int");
    let other = SupportLang::C.ast_grep("void f(int){}");
    for node in [bad.root(), other.root(), call(&clean.root()).unwrap()] {
        assert!(matches!(
            Target::new(BTreeMap::from([
                ("a", Some(clean.root())),
                ("b", Some(node))
            ])),
            Err(Gap::Unsupported)
        ));
    }
}

#[test]
fn do_not_drop_unknown_candidates_or_guess_by_spelling() {
    for other in [
        "void f(int,int=0);",
        "void f(int,...);",
        "void f(int&);",
        "void f(int*);",
        "void f(int),f(bool);",
        "int f(double);",
        "static void f(int);",
        "template<class T> void f(T);",
        "inline namespace n {void f(int);}",
        "namespace n::inline v1 {void f(int);}",
        "using namespace n;",
        "void f( ;",
        "\n#ifdef X\nvoid f(int);\n#endif\n",
        &format!(
            "{}void f(int);{}",
            "namespace n {".repeat(33),
            "}".repeat(33)
        ),
    ] {
        assert_eq!(
            pick(&format!("void f(double){{}} {other} void g(){{::f(1);}}")),
            Err(Gap::Unsupported),
            "{other}"
        );
    }
    for expr in [
        "f(1)",
        "n::f(1)",
        "x.f(1)",
        "::f(1u)",
        "::f(037)",
        "::f(2147483648)",
        "::f({1})",
        "::f(1+2)",
        "::f<1>(1)",
    ] {
        assert_eq!(
            pick(&format!("void f(int){{}} void g(){{{expr};}}")),
            Err(Gap::Unsupported),
            "{expr}"
        );
    }
}

proptest::proptest! {
    #[test]
    fn source_ranges_survive_arbitrary_prefixes(prefix in "(?s).{0,100}") {
        let src=format!("{prefix}\nvoid f(double){{}} void g(){{::f(0.5);}}");
        let tree=SupportLang::Cpp.ast_grep(&src);
        if let Ok(index)=Target::new(BTreeMap::from([("u",Some(tree.root()))])) {
            for n in tree.root().dfs().filter(|n|n.kind()=="call_expression") {
                if let Ok(hit)=index.resolve("u",&n,literal){
                    for site in [hit.call.node,hit.declaration,hit.definition.node] {
                        assert_eq!(&src[site.range()],site.text());
                    }
                }
            }
        }
    }
}
