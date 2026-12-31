use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{coverage::Coverage, Inventory};
use lintpile_syntax::rust_calls::WrittenCalls;

fn collect(text: &str) -> Option<WrittenCalls> {
    let tree = SupportLang::Rust.ast_grep(text);
    WrittenCalls::collect(&tree.root(), "game.rs")
}

#[test]
fn recursive_helpers_are_local_to_their_receiver() {
    let source="/* λ */ impl A { fn draw(&self) { self.paint(); } fn paint(&self) { self.draw(); Self::commit(); } fn commit() { self::submit(); } }
        impl B { fn paint(&self) { clear(); } }
        fn clear() {} fn submit() {}";
    let calls = collect(source).unwrap();
    let paths = calls.paths_from("A::draw").unwrap();
    assert_eq!(paths.inventory(), Inventory::Complete);
    let end = String::from("submit");
    let Coverage::Covered(path) = paths.witness(&end) else {
        panic!()
    };
    let text = std::iter::once(path.first)
        .chain(path.rest)
        .map(|edge| {
            assert_eq!(edge.site.path, "game.rs");
            let span = edge.site.span.unwrap();
            &source[span.start..span.end]
        })
        .collect::<Vec<_>>();
    assert_eq!(text, ["self.paint", "Self::commit", "self::submit"]);
    assert_eq!(paths.witness(&"clear".into()), Coverage::Missing(()));
    assert!(matches!(
        paths.witness(&"A::draw".into()),
        Coverage::Covered(_)
    ));
    assert!(calls.paths_from("paint").is_none());
}

#[test]
fn gaps_do_not_certify_absence_or_hide_witnesses() {
    let source = "fn update(){ other.save(); log!(); fn never(){ save(); } load::<u8>(); }
        fn load<T>(){ ::backend::fetch(); }
        fn save(){}";
    let calls = collect(source).unwrap();
    let callers = calls.paths_to("backend::fetch").unwrap();
    assert_eq!(
        callers.reached().map(String::as_str).collect::<Vec<_>>(),
        ["load", "update"]
    );
    assert_eq!(callers.witness(&"save".into()), Coverage::Unknown);
    assert!(calls.paths_to("missing").is_none());
    let paths = calls.paths_from("update").unwrap();
    assert_eq!(paths.inventory(), Inventory::Partial);
    assert_eq!(paths.witness(&"save".into()), Coverage::Unknown);
    assert!(matches!(
        paths.witness(&"backend::fetch".into()),
        Coverage::Covered(_)
    ));
    assert!(calls.paths_from("never").is_none());
    let ambiguous = collect(
        "impl A { fn load() { save(); } } impl B for A { fn load(){} } fn run(){ A::load(); }",
    )
    .unwrap();
    assert!(ambiguous.paths_from("A::load").is_none());
    assert_eq!(
        ambiguous.paths_from("run").unwrap().witness(&"save".into()),
        Coverage::Unknown
    );
    let malformed = SupportLang::Rust.ast_grep("fn run() { load( }");
    assert!(WrittenCalls::collect(&malformed.root(), "bad.rs").is_none());
}
