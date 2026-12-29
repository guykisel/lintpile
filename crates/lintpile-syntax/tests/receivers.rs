use lintpile_core::{
    coverage::Coverage,
    first_use::Attribution,
    Inventory::{Complete, Partial},
    Span,
};
use lintpile_syntax::cpp_receivers::{collect, Duration};
use proptest::prelude::*;

#[path = "../examples/guarded_calls.rs"]
mod example;
use example::{ignored_dependency, snapshot_write};

#[test]
fn match_the_tested_object_not_the_receiver_spelling() {
    let source = "// café\r\nvoid Item::Save(SaveContext* c, SaveContext* other, Input i) {
        if ((!(c->IsCollecting()))) {
            int pad = 0;
            auto* alias = c;
            { auto c = other; c->AddDependency(i); }
            alias->AddDependency(i);
            c->AddDependency(i);
        } else c->AddDependency(i);
        c->AddDependency(i);
    }";
    let text = |s: Span| &source[s.start..s.end];
    let facts = collect(source);
    assert_eq!(facts.inventory, Complete);
    let sites = facts.sites;
    assert_eq!(sites.len(), 5);
    assert_eq!(
        sites
            .iter()
            .map(|s| ignored_dependency(s).map(text))
            .collect::<Vec<_>>(),
        [
            None,
            Some("c->IsCollecting()"),
            Some("c->IsCollecting()"),
            None,
            None
        ]
    );
    assert_eq!(text(sites[1].call.span), "alias->AddDependency(i)");
    assert_eq!(text(sites[1].call.receiver.binding), "alias");
    assert_eq!(text(sites[1].call.receiver.storage), "c");
    assert_eq!(text(sites[0].call.receiver.parameter), "other");
    assert_eq!(sites[4].guards.len(), 0);
}

#[test]
fn fallthrough_else_and_nested_guards_have_distinct_polarities() {
    let source = "void f(SaveContext* c, Input i, Writer& w) {
        if (w.Ready()) { return; }
        if (c->IsCollecting()) {} else c->AddDependency(i);
        if (!c->IsCollecting()) return;
        c->AddDependency(i);
    }
    void g(Other* c, Input i) { if (!c->IsCollecting()) c->AddDependency(i); }";
    let facts = collect(source);
    assert_eq!(facts.inventory, Complete);
    assert_eq!(facts.sites.len(), 3);
    assert!(ignored_dependency(&facts.sites[0]).is_some());
    assert_eq!(facts.sites[0].guards.len(), 2);
    assert!(ignored_dependency(&facts.sites[1]).is_none());
    assert!(ignored_dependency(&facts.sites[2]).is_none());
}

#[test]
fn a_reference_to_a_copy_is_not_a_reference_to_the_owner() {
    let source = "void exportData(Writer& w) {
        auto& direct = w;
        auto snapshot = direct;
        auto& indirect = snapshot;
        indirect.Append(); direct.Append();
    }";
    let facts = collect(source);
    assert_eq!(facts.inventory, Complete);
    assert_eq!(facts.sites.len(), 2);
    let copy = snapshot_write(&facts.sites[0]).map(|s| &source[s.start..s.end]);
    assert_eq!(copy, Some("snapshot"));
    assert!(snapshot_write(&facts.sites[1]).is_none());
}

#[test]
fn join_local_read_and_output_by_declaration_before_attributing_credit() {
    for (qualifier, expected) in [
        ("", Duration::Automatic),
        ("static", Duration::Static),
        ("thread_local", Duration::ThreadLocal),
    ] {
        let source = format!(
            "void emit(Config& cfg, Writer& out) {{
            {qualifier} const auto quality = cfg.Read();
            {{ auto quality = cfg.Other(); out.Write(quality); }}
            out.Write(quality);
        }}"
        );
        let facts = collect(&source);
        assert_eq!(facts.inventory, Complete);
        let read = &facts.sites[0];
        let Some((binding, duration)) = read.initializes else {
            unreachable!()
        };
        assert_eq!(duration, expected);
        assert_ne!(facts.sites[2].call.argument, Some(binding));
        assert_eq!(facts.sites[3].call.argument, Some(binding));
        // One input affects one output per job. Static storage spans both
        // threads here; thread-local storage only spans jobs on one thread.
        let mut credits = Attribution::new();
        for (job, thread) in [(1, 0), (2, 1), (3, 1)] {
            let at = read.call.span;
            match duration {
                Duration::Automatic => credits.record(job, at),
                Duration::Static => credits.once((binding.start, None), job, at),
                Duration::ThreadLocal => credits.once((binding.start, Some(thread)), job, at),
            }
        }
        let covered = |job| matches!(credits.coverage(&job, Complete), Coverage::Covered(_));
        assert_eq!(
            [covered(1), covered(2), covered(3)],
            [true, qualifier != "static", qualifier.is_empty()]
        );
    }
}

#[test]
fn refuse_incomplete_functions_without_losing_independent_sites() {
    for body in [
        "c = other; c->Do();",
        "auto c = c->Read();",
        "auto x = c, y = other; x->Do();",
        "static auto held = c; held->Do();",
        "if (int c = 1; c->Ready()) c->Do();",
        "if (c->Ready() || other->Ready()) c->Do();",
        "if (c->Ready()) { auto later = [&]{c->Do();}; }",
        "while (c->Ready()) c->Do();",
        "if (c->Ready()) { change(c); c->Do(); }",
    ] {
        let source = format!(
            "void f(C* c, C* other) {{ c->Before(); {body} }} void g(C& c) {{ c.After(); }}"
        );
        let facts = collect(&source);
        assert_eq!(facts.inventory, Partial, "{body}");
        assert_eq!(facts.sites.len(), 1, "{body}");
        assert_eq!(facts.sites[0].call.method, "After");
    }
    let broken = collect("void f(C& c) { if(c.Ready( c.Do(); }");
    assert_eq!(broken.inventory, Partial);
    assert_eq!(broken.sites.len(), 0);
    let deep = format!(
        "void f(C& c) {{ {} c.Do(); {} }}",
        "{".repeat(1000),
        "}".repeat(1000)
    );
    assert_eq!(collect(&deep).inventory, Partial);
}

proptest! {
    #[test]
    fn arbitrary_source_is_repeatable_and_spans_slice_the_input(prefix in ".{0,50}", body in ".{0,80}") {
        let source = format!("// {prefix}\r\nvoid f(C& c) {{ c.Do(); {body} }}");
        let facts = collect(&source);
        prop_assert_eq!(&facts, &collect(&source));
        for site in facts.sites {
            let span = site.call.span;
            prop_assert!(source.get(span.start..span.end).is_some());
        }
    }
}

#[test]
fn existing_trees_must_be_complete_cpp_roots() {
    use ast_grep_language::{LanguageExt, SupportLang};
    use lintpile_syntax::cpp_receivers::from_root;
    let source = "// π\nvoid f(Writer& w) { if(w.Ready()) w.Append(); }";
    let tree = SupportLang::Cpp.ast_grep(source);
    let root = tree.root();
    assert_eq!(from_root(&root), collect(source));
    for child in root.children() {
        assert_eq!(from_root(&child).inventory, Partial);
    }
    let c = SupportLang::C.ast_grep("void f() {}");
    assert_eq!(from_root(&c.root()).inventory, Partial);
    let broken = SupportLang::Cpp.ast_grep("void f() {");
    assert_eq!(from_root(&broken.root()).inventory, Partial);
}
