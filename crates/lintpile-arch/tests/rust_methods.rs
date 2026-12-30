use lintpile_arch::rust_methods::{
    Atom::{Field, Test},
    Member, Methods, Term,
};
use tree_sitter::Parser;

fn inspect(source: &str) -> Option<Methods<'_>> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_rust::LANGUAGE.into())
        .ok()?;
    let tree = parser.parse(source, None)?;
    Methods::collect(tree.root_node().named_child(0)?, source)
}

#[test]
fn same_method_count_different_groups_and_an_incidental_bridge() {
    let text = r"impl Player {
        fn save(&self) { self.items.write(); self.log(); }
        fn load(&mut self) { self.items = self.cache; }
        fn draw(&self) { self.sprite.draw(); self.log(); }
        fn hide(&mut self) { self.sprite.visible = false; }
        fn log(&self) {}
    }";
    let split = inspect(text).unwrap();
    assert_eq!(
        split.groups(|key| matches!(key, Member::Field(_))).unwrap(),
        [vec!["draw", "hide"], vec!["load", "save"], vec!["log"]]
    );
    assert_eq!(split.groups(|_| true).unwrap().len(), 1);
    let connected = text.replace("self.log();", "self.trace.record();");
    let joined = inspect(&connected).unwrap();
    assert_eq!(
        joined.groups(|_| true).unwrap(),
        [vec!["draw", "hide", "load", "save"], vec!["log"]]
    );
    assert_eq!(
        joined.groups(|key| key != Member::Field("trace")),
        split.groups(|key| matches!(key, Member::Field(_)))
    );
    let site = joined.uses("draw").unwrap().sites()[&Member::Field("trace")][0];
    assert_eq!(&connected[site.start..site.end], "trace");
}

#[test]
fn compare_exact_terms_not_counts_or_expression_order() {
    let source = r"impl Match {
        fn join(&self) -> bool { self.ready && !self.paused }
        fn enter(&self) -> bool { (!self.paused) && /* 街 */ self.ready }
        fn retry(&self) -> bool { self.ready && !self.hidden }
        fn resume(&self) -> bool { self.ready && self.paused }
        fn queue(&self) -> bool { self.ready }
        fn either(&self) -> bool { self.ready || self.paused }
    }";
    let methods = inspect(source).unwrap();
    let same = methods.compare("join", "enter").unwrap();
    assert!(same.left_only.is_empty() && same.right_only.is_empty());
    let changed = methods.compare("enter", "retry").unwrap();
    let site = changed.left_only[&Term::Negated(Field("paused"))][0];
    assert_eq!(&source[site.start..site.end], "!self.paused");
    let site = changed.right_only[&Term::Negated(Field("hidden"))][0];
    assert_eq!(&source[site.start..site.end], "!self.hidden");
    let flipped = methods.compare("join", "resume").unwrap();
    assert!(flipped
        .right_only
        .contains_key(&Term::Positive(Field("paused"))));
    let lost = methods.compare("join", "queue").unwrap();
    assert!(lost.left_only.contains_key(&Term::Negated(Field("paused"))));
    assert_eq!(lost.right_only.len(), 0);
    assert!(methods.compare("join", "either").is_none());
    assert!(methods.compare("join", "missing").is_none());
}

#[test]
fn opaque_members_do_not_justify_separation_or_erase_a_known_pair() {
    let source = r"impl A {
        fn calc(&self) { fn nested() { let _ = other.hidden; } self.run::<i32>(); self.r#type.tick(); }
        fn a(&self) -> bool { !self.ready && !self.ready }
        fn b(&self) -> bool { self.ready }
        fn c(&self) -> bool { !(self.ready) }
        fn number(&self) -> u8 { self.byte }
        fn indirect(&self) { trace!(self.ready); }
    }";
    let methods = inspect(source).unwrap();
    assert_eq!(methods.groups(|_| true), None);
    let uses = methods.uses("calc").unwrap().sites();
    assert!(uses.contains_key(&Member::Method("run")));
    assert!(uses.contains_key(&Member::Field("type")));
    assert_eq!(uses.len(), 3);
    assert_eq!(
        methods.compare("a", "b").unwrap().left_only[&Term::Negated(Field("ready"))].len(),
        2
    );
    assert_eq!(methods.compare("a", "c").unwrap().left_only.len(), 0);
    assert!(methods.compare("b", "number").is_none());
    for invalid in [
        "impl A { fn a() {} fn a() {} }",
        "impl A { methods!(); }",
        "impl A { fn f(&self) { self. } }",
    ] {
        assert!(inspect(invalid).is_none(), "{invalid}");
    }
}

#[test]
fn compare_an_edited_guard_with_its_prior_contract() {
    let before="impl Audit { fn clean(&self) -> bool { self.errors.is_empty() && self.malformed.is_empty() } }";
    let after = before.replace(" && self.malformed.is_empty()", "");
    let left = inspect(before).unwrap();
    let right = inspect(&after).unwrap();
    let delta = left
        .guard("clean")
        .unwrap()
        .difference(right.guard("clean").unwrap())
        .unwrap();
    let key = Term::Positive(Test {
        field: "malformed",
        method: "is_empty",
    });
    let site = delta.left_only[&key][0];
    assert_eq!(&before[site.start..site.end], "self.malformed.is_empty()");
    assert_eq!(delta.right_only.len(), 0);
    let annotated = before.replace("is_empty()", "is_empty(/* no arguments */)");
    let noted = inspect(&annotated).unwrap();
    let same = left
        .guard("clean")
        .unwrap()
        .difference(noted.guard("clean").unwrap())
        .unwrap();
    assert!(same.left_only.is_empty() && same.right_only.is_empty());
    let unresolved = before.replace("is_empty()", "contains(&id)");
    assert!(inspect(&unresolved).unwrap().guard("clean").is_none());
}
