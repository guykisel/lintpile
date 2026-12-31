#[path = "../examples/python_calls.rs"]
mod checks;
use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::Span;
use lintpile_syntax::{
    python_calls::{Mismatch, Signature, Supply},
    script::{top_level_calls, ScriptCall},
};

fn signature(source: &str) -> Option<Signature> {
    let tree = SupportLang::Python.ast_grep(source);
    let function = tree
        .root()
        .dfs()
        .find(|node| node.kind() == "function_definition")?;
    Signature::from_function(&function)
}

#[test]
fn bind_values_not_written_positions_or_runtime_equality() {
    checks::main().unwrap();
    let declaration =
        "def select(tree: Tree, /, label='é', *, enabled: bool=False, target: str): pass";
    let sig = signature(declaration).unwrap();
    let source="select(root, # comment\n target='pc', label=wrap('街'))\nselect(root, enabled=False, target='pc')";
    let tree = SupportLang::Python.ast_grep(source);
    let root = tree.root();
    let mut calls = top_level_calls(&root).unwrap();
    let first = calls.next().unwrap();
    let bound = sig.bind(&first).unwrap().unwrap();
    for (formal, expected) in [
        ("tree", "root"),
        ("target", "'pc'"),
        ("label", "wrap('街')"),
    ] {
        let Supply::Explicit(site) = bound[formal] else {
            panic!("expected actual")
        };
        assert_eq!(&source[site.start..site.end], expected);
    }
    let site = checks::reset(&sig, &first, "enabled").unwrap();
    assert_eq!(&declaration[site.start..site.end], "False");
    let second = calls.next().unwrap();
    assert_eq!(checks::reset(&sig, &second, "enabled"), None);
    assert_eq!(checks::incompatible(&sig, &second), None);
    let normalized = signature("def select(Ｋ): pass").unwrap();
    let tree = SupportLang::Python.ast_grep("select(K=2)");
    let call = top_level_calls(&tree.root()).unwrap().next().unwrap();
    assert_eq!(
        normalized.bind(&call).unwrap().unwrap()["K"],
        Supply::Explicit(Span::new(9, 10))
    );
}

#[test]
fn conflicts_point_to_the_call_or_the_missing_formal() {
    let sig = signature("def f(a, /, b, *, c): pass").unwrap();
    for (source, expected) in [
        (
            "f(a=0,b=1,c=2)",
            Mismatch::UnexpectedKeyword(Span::new(2, 3)),
        ),
        ("f(0,1,2)", Mismatch::ExcessPositional(Span::new(6, 7))),
        ("f(0,1,b=2,c=3)", Mismatch::MultipleValues(Span::new(6, 7))),
        ("f(0,1)", Mismatch::Missing(Span::new(18, 19))),
    ] {
        let tree = SupportLang::Python.ast_grep(source);
        let call = top_level_calls(&tree.root()).unwrap().next().unwrap();
        assert_eq!(
            checks::incompatible(&sig, &call),
            Some(expected),
            "{source}"
        );
    }
}

#[test]
fn unknown_is_not_a_default_or_a_conflict() {
    for source in [
        "@wrap\ndef f(x): pass",
        "def f(*args): pass",
        "def f(**kw: str): pass",
        "def f(*args: int): pass",
        "def f(a=1,b): pass",
        "def f(K,Ｋ): pass",
        "def f(a, b=): pass",
    ] {
        assert!(signature(source).is_none(), "{source}");
    }
    let sig = signature("def f(flag=False): pass").unwrap();
    for source in [
        "f(*args)",
        "f(typo=True, **kw)",
        "f(x for x in values)",
        "f(flag=)",
    ] {
        let tree = SupportLang::Python.ast_grep(source);
        let call = tree.root().dfs().find_map(ScriptCall::from_node).unwrap();
        assert_eq!(sig.bind(&call), None, "{source}");
    }
}
