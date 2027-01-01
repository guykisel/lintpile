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

#[test]
fn applying_a_path_resumes_only_on_normal_return() {
    use lintpile_syntax::selected_path::{follow, Stop};
    let caller = SupportLang::Python.ast_grep("open()\nhelper()\nclose()");
    let helper = SupportLang::Python.ast_grep("save()\nexit()\nlate()");
    for end in ["return", "failure", "unknown"] {
        let path = follow(&caller.root(), |stmt| match stmt.text().as_ref() {
            "open()" => Some(Step::Emit("open")),
            "helper()" => Some(Step::Apply(follow(
                &helper.root(),
                |operation| match operation.text().as_ref() {
                    "save()" => Some(Step::Emit("save")),
                    "exit()" if end == "return" => Some(Step::Return),
                    "exit()" if end == "failure" => Some(Step::Fail),
                    "exit()" => None,
                    _ => Some(Step::Emit("late")),
                },
            ))),
            _ => Some(Step::Emit("close")),
        });
        if end == "return" {
            assert_eq!(path.events, ["open", "save", "close"]);
            assert_eq!(path.stop, None);
        } else {
            assert_eq!(path.events, ["open", "save"]);
            let stop = path.stop.unwrap();
            assert_eq!(matches!(stop, Stop::Failed(_)), end == "failure");
            assert_eq!(stop.site().start, 7);
        }
    }
}
