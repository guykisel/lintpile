use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_syntax::selected_path::{walk, Step};

#[test]
fn nested_selection_resumes_then_stops_without_visiting_the_suffix() {
    let text = "begin()\nif enabled:\n    if active:\n        prepare()\n    load()\npublish()\ngap()\nlate()";
    let tree = SupportLang::Python.ast_grep(text);
    let (events, stop) = walk(&tree.root(), |stmt| match stmt.kind().as_ref() {
        "if_statement" => Some(Step::Enter(stmt.field("consequence")?)),
        _ if stmt.text() == "gap()" => None,
        _ => Some(Step::Emit(stmt.text().into_owned())),
    });
    assert_eq!(events, ["begin()", "prepare()", "load()", "publish()"]);
    let site = stop.unwrap();
    assert_eq!(&text[site.start..site.end], "gap()");
}

#[test]
fn a_misclassified_block_cannot_reenter_the_same_statement() {
    let tree = SupportLang::Python.ast_grep("if active:\n    run()");
    let mut visits = 0;
    let (events, stop) = walk::<()>(&tree.root(), |stmt| {
        visits += 1;
        (visits == 1).then(|| Step::Enter(stmt.clone()))
    });
    assert_eq!(visits, 1);
    assert_eq!(events.len(), 0);
    assert!(stop.is_some());
}
