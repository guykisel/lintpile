use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_core::{
    exits::{Effect, Gap, Node, Operand, Outcome},
    Inventory,
};
use lintpile_syntax::{
    cpp_flow::{self, Actions, Contracts, Site},
    SyntaxNode,
};

#[path = "../examples/scoped_cleanup.rs"]
mod example;
use example::{changed, graph, outstanding, paths};

fn program(body: &str) -> String {
    format!("void paint(State& x) {{ x.Red(); }}\nint drawOne(State& s, bool early, bool draw, bool keep) {{ {body} }}")
}

#[test]
fn only_constructed_objects_are_destroyed_and_in_reverse_order() {
    let src = program("/* λ */ if (early) return 0; Target target{s}; Save outer{s}; { Save inner{s}; paint(s); if (draw) return s.tint; } return 0;");
    let flow = graph(&src).unwrap();
    let report = paths(&flow);
    assert_eq!(report.inventory(), Inventory::Complete);
    let [normal, early_inside, before] = report.exits.as_slice() else {
        panic!()
    };
    assert!(before.handles.is_empty());
    assert_eq!(before.at.span.start, src.find("return 0;").unwrap());
    assert_eq!(normal.at.span.start, src.rfind("return 0;").unwrap());
    assert_eq!(early_inside.outcome, Outcome::Returned(Some(2)));
    let text = |site: Site| &src[site.span.start..site.span.end];
    assert_eq!(text(early_inside.at), "return s.tint;");
    for exit in [normal, early_inside] {
        let cleanup: Vec<_> = exit
            .path
            .iter()
            .filter_map(|&id| match flow.nodes[id] {
                Node::Apply { at, .. } if at.cleanup => Some(text(at)),
                Node::Test { .. } | Node::Apply { .. } | Node::End { .. } | Node::Opaque { .. } => {
                    None
                }
            })
            .collect();
        assert_eq!(
            cleanup,
            ["Save inner{s};", "Save outer{s};", "Target target{s};"]
        );
        let life = &exit.handles[&7];
        assert!(!life.acquired.cleanup);
        assert!(life.released.unwrap().cleanup);
        assert_eq!(life.acquired.span, life.released.unwrap().span);
        assert_eq!(changed(exit), None);
    }
}

#[test]
fn swapped_guard_declarations_change_the_surviving_write() {
    for (order, white) in [
        ("Save outer{s}; Reset reset{s};", false),
        ("Reset reset{s}; Save outer{s};", true),
    ] {
        let source = program(&format!("{order} paint(s); return s.tint;"));
        for (actual, value) in [(&source, 2), (&source.replace("State& x", "State x"), 1)] {
            let report = paths(&graph(actual).unwrap());
            let exit = &report.exits[0];
            assert_eq!(exit.outcome, Outcome::Returned(Some(value)));
            assert_eq!(changed(exit).is_some(), white);
            if let Some(site) = changed(exit) {
                assert!(site.cleanup);
                assert_eq!(&actual[site.span.start..site.span.end], "Reset reset{s};");
            }
        }
    }
}

#[test]
fn shadowed_snapshot_and_normal_block_continuation() {
    let source = program("Save outer{s}; paint(s); { Save outer{s}; } return s.tint;");
    let report = paths(&graph(&source).unwrap());
    let exit = &report.exits[0];
    assert_eq!(exit.outcome, Outcome::Returned(Some(2)));
    assert!(changed(exit).is_none());
}

#[test]
fn arm_scope_ends_before_the_next_statement() {
    let source = program("if (draw) { Reset reset{s}; } else if (early) return 0; return s.tint;");
    let report = paths(&graph(&source).unwrap());
    assert_eq!(report.inventory(), Inventory::Complete);
    let [first, second, third] = report.exits.as_slice() else {
        panic!()
    };
    assert_eq!(first.outcome, Outcome::Returned(Some(1)));
    assert_eq!(second.outcome, Outcome::Returned(Some(0)));
    assert_eq!(third.outcome, Outcome::Returned(Some(3)));
}

#[test]
fn repeated_conditions_do_not_create_spurious_leaks() {
    let source = program(
        "Target target{s}; if (draw) take(s); if (keep) return; if (!draw) return; else drop(s);",
    )
    .replace("int drawOne", "void drawOne");
    let report = paths(&graph(&source).unwrap());
    assert_eq!(report.inventory(), Inventory::Complete);
    assert_eq!(report.exits.len(), 4);
    for exit in report.exits {
        let (draw, keep) = (exit.choices["draw"], exit.choices["keep"]);
        let ids: Vec<_> = outstanding(&exit).into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, if draw && keep { vec![8] } else { vec![] });
        if draw && !keep {
            assert_eq!(exit.outcome, Outcome::Fallthrough);
            assert_eq!(exit.at.span.start, source.len() - 1);
        } else {
            assert_eq!(exit.outcome, Outcome::Returned(None));
        }
    }
}

#[test]
fn condition_sites_survive_negation_and_identical_successors() {
    let src = program(
        "/* λ */ if (draw) {} else {} if (!draw) return 0; if (draw) return s.tint; return 0;",
    );
    let flow = graph(&src).unwrap();
    let report = paths(&flow);
    assert_eq!(report.inventory(), Inventory::Complete);
    assert_eq!(report.exits.len(), 2);
    for exit in &report.exits {
        let sites: Vec<_> = flow
            .decisions(exit)
            .map(|(at, v)| (at.start, &src[at.start..at.end], v))
            .collect();
        let draw = exit.choices["draw"];
        let mut expected = vec![
            (src.find("(draw)").unwrap() + 1, "draw", draw),
            (src.find("!draw").unwrap(), "!draw", !draw),
        ];
        if draw {
            expected.push((src.rfind("(draw)").unwrap() + 1, "draw", true));
        }
        assert_eq!(sites, expected);
    }
}

#[test]
fn gaps_never_create_cleanup_credit_or_erase_an_independent_exit() {
    for unsupported in [
        "Mystery unknown{s};",
        "callback(s);",
        "while (draw) paint(s);",
        "return compute();",
        "throw 0;",
        "if (init(); draw) drop(s);",
        "if (other()) drop(s);",
        "static Target target{s};",
    ] {
        let source = program(&format!(
            "take(s); if (early) return 0; {unsupported} return 0;"
        ));
        let report = paths(&graph(&source).unwrap());
        assert_eq!(report.first_gap.unwrap().1, Gap::Opaque, "{unsupported}");
        let [witness] = report.exits.as_slice() else {
            panic!()
        };
        assert!(witness.choices["early"]);
        assert_eq!(outstanding(witness)[0].0, 8);
    }
}

#[test]
fn reject_hidden_control_and_invalid_lifetime_contracts() {
    struct Invalid;
    impl Contracts<'_, bool, u8, u8> for Invalid {
        fn condition(&self, _: &SyntaxNode<'_>) -> Option<(bool, bool)> {
            None
        }
        fn result(&self, _: &SyntaxNode<'_>) -> Option<Operand<u8, u8>> {
            None
        }
        fn actions(&self, stmt: &SyntaxNode<'_>) -> Option<Actions<u8, u8>> {
            Some(match stmt.text().as_ref() {
                "bad();" => Actions {
                    now: vec![Effect::Throw],
                    cleanup: vec![],
                },
                "many();" => Actions {
                    now: vec![Effect::Acquire(8); 4096],
                    cleanup: vec![],
                },
                _ => Actions {
                    now: vec![],
                    cleanup: vec![Effect::Release(Operand::Value(8))],
                },
            })
        }
    }
    for body in ["bad();", "many();", "not_a_declaration();"] {
        let tree = SupportLang::Cpp.ast_grep(format!("void f(){{{body}}}"));
        let root = tree.root();
        assert!(cpp_flow::lower(&root.named_children().next().unwrap(), &Invalid).is_none());
    }
    for bad in [
        "return (s.tint;",
        "\n#ifdef FLAG\n paint(s);\n#endif\n",
        &format!("{}return 0;{}", "{".repeat(35), "}".repeat(35)),
    ] {
        assert!(graph(&program(bad)).is_none());
    }
}

proptest::proptest! {
    #[test]
    fn all_sites_are_utf8_ranges(fragment in "(?s).{0,120}") {
        let src=program(&format!("if (early) return 0; {fragment} return s.tint;"));
        if let Some(flow)=graph(&src) {
            for node in &flow.nodes {
                match node {
                    Node::Test{yes,no,..}=>assert!(*yes<flow.nodes.len() && *no<flow.nodes.len()),
                    Node::Apply{at,..}|Node::End{at}|Node::Opaque{at}=>assert!(src.get(at.span.start..at.span.end).is_some()),
                }
            }
        }
    }
}

#[test]
fn copying_a_handle_does_not_copy_the_allocation() {
    // Resolve the three helper contracts separately. Passing a handle by value
    // alone doesn't tell us whether the referenced allocation was released.
    struct Handles;
    impl Contracts<'_, bool, &'static str, u8> for Handles {
        fn condition(&self, _: &SyntaxNode<'_>) -> Option<(bool, bool)> {
            None
        }
        fn result(&self, _: &SyntaxNode<'_>) -> Option<Operand<&'static str, u8>> {
            None
        }
        fn actions(&self, stmt: &SyntaxNode<'_>) -> Option<Actions<&'static str, u8>> {
            use Effect::{Acquire, Release, Set};
            use Operand::{Load, Value};
            let now = match stmt.text().as_ref() {
                "Handle h = get();" => vec![
                    Acquire(7),
                    Set {
                        to: "h",
                        from: Value(7),
                    },
                ],
                "Handle other = get();" => vec![
                    Acquire(8),
                    Set {
                        to: "other",
                        from: Value(8),
                    },
                ],
                "clearCopy(h);" => vec![],
                "releaseCopy(h);" => vec![Release(Load("h"))],
                "releaseCopy(other);" => vec![Release(Load("other"))],
                _ => return None,
            };
            Some(Actions {
                now,
                cleanup: vec![],
            })
        }
    }
    for (call, expected) in [
        ("clearCopy(h);", vec![7, 8]),
        ("releaseCopy(h);", vec![8]),
        ("releaseCopy(other);", vec![7]),
    ] {
        let tree = SupportLang::Cpp.ast_grep(format!(
            "void work() {{ Handle h = get(); Handle other = get(); {call} }}"
        ));
        let root = tree.root();
        let flow = cpp_flow::lower(&root.named_children().next().unwrap(), &Handles).unwrap();
        let paths = lintpile_core::exits::analyze(
            &flow.nodes,
            flow.entry,
            &std::collections::BTreeMap::new(),
            10,
        );
        assert_eq!(paths.first_gap, None);
        let exit = &paths.exits[0];
        assert_eq!(exit.value(&"h").unwrap().0, 7);
        assert_eq!(
            exit.handles
                .iter()
                .filter(|(_, v)| v.released.is_none())
                .map(|(&k, _)| k)
                .collect::<Vec<_>>(),
            expected
        );
    }
}
