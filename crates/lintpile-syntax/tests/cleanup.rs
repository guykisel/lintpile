use lintpile_core::{
    exits::{Gap, Outcome},
    Inventory, Span,
};

#[path = "../examples/cleanup.rs"]
mod example;
use example::{ownership, parse, tint_change, Completion, Problem};

const HANDOFF: &str = "{
    if (failed) return 0;
    saved=Tint; Tint=2; AcquireA(); h=7;
    try {
        if (early) return 0;
        if (give) return h;
        return 0;
    } finally {
        if (clear) h=0;
        if (release) ReleaseA();
        if (restore) Tint=saved; else Tint=3;
        if (cancel) throw new OperationCanceledException();
    }
}";

#[cfg(test)]
fn site(source: &str, text: &str) -> Span {
    let Some(start) = source.find(text) else {
        panic!("missing {text}")
    };
    Span::new(start, start + text.len())
}

// Expand the don't-care choices back to individual inputs. Every input must
// match exactly one path, including short circuits and replacement throws.
#[cfg(test)]
fn select<'a>(paths: &'a [Completion<'_>], flags: &[(&str, bool)]) -> &'a Completion<'a> {
    let mut matching = paths.iter().filter(|exit| {
        exit.choices
            .iter()
            .all(|(&name, &v)| flags.contains(&(name, v)))
    });
    let Some(exit) = matching.next() else {
        panic!("missing exit for {flags:?}")
    };
    assert!(matching.next().is_none());
    exit
}

#[test]
fn evaluated_payload_and_effective_exit_for_every_input() {
    let report = parse(HANDOFF).unwrap().paths();
    assert_eq!(report.inventory(), Inventory::Complete);
    for bits in 0u8..128 {
        let [failed, early, give, clear, release, restore, cancel] =
            [1, 2, 4, 8, 16, 32, 64].map(|mask| bits & mask != 0);
        let exit = select(
            &report.exits,
            &[
                ("failed", failed),
                ("early", early),
                ("give", give),
                ("clear", clear),
                ("release", release),
                ("restore", restore),
                ("cancel", cancel),
            ],
        );
        if failed {
            assert_eq!(exit.at, site(HANDOFF, "return 0;"));
            assert_eq!(exit.outcome, Outcome::Returned(Some(0)));
            assert!(exit.handles.is_empty());
            assert_eq!(exit.value(&"Tint"), Some(&(1, None)));
            continue;
        }
        let payload = if !early && give { 7 } else { 0 };
        let actual = if cancel {
            site(HANDOFF, "throw new OperationCanceledException();")
        } else if payload == 7 {
            site(HANDOFF, "return h;")
        } else {
            let (start, text) = HANDOFF
                .match_indices("return 0;")
                .nth(if early { 1 } else { 2 })
                .unwrap();
            Span::new(start, start + text.len())
        };
        assert_eq!(exit.at, actual);
        assert_eq!(
            exit.outcome,
            if cancel {
                Outcome::Threw
            } else {
                Outcome::Returned(Some(payload))
            }
        );
        assert_eq!(exit.value(&"h").unwrap().0, if clear { 0 } else { 7 });
        assert_eq!(exit.value(&"Tint").unwrap().0, if restore { 1 } else { 3 });
        assert_eq!(
            tint_change(exit),
            (!restore).then(|| site(HANDOFF, "Tint=3;"))
        );
        let acquired = site(HANDOFF, "AcquireA();");
        let released = site(HANDOFF, "ReleaseA();");
        assert_eq!(exit.handles[&7].acquired, acquired);
        assert_eq!(exit.handles[&7].released, release.then_some(released));
        let expected = if !cancel && payload == 7 {
            release.then_some(Problem::ReturnedAfterRelease(released))
        } else {
            (!release).then_some(Problem::Lost(acquired))
        };
        assert_eq!(ownership(exit).remove(&7), expected);
    }
}

#[test]
fn replacement_skips_the_current_tail_but_not_an_outer_cleanup() {
    for nested in [false, true] {
        let prefix = "try { return 0; } finally { if (restore) Tint=saved; else Tint=3;
            if (cancel) throw new OperationCanceledException();";
        let suffix = "if (release) ReleaseA(); }";
        let cleanup = if nested {
            format!("try {{ {prefix} }} }} finally {{ {suffix}")
        } else {
            format!("{prefix} {suffix}")
        };
        let source = format!("{{ saved=Tint; AcquireA(); Tint=2; {cleanup} }}");
        let paths = parse(&source).unwrap().paths();
        assert_eq!(paths.inventory(), Inventory::Complete);
        for bits in 0u8..8 {
            let [restore, cancel, release] = [1, 2, 4].map(|mask| bits & mask != 0);
            let exit = select(
                &paths.exits,
                &[
                    ("restore", restore),
                    ("cancel", cancel),
                    ("release", release),
                ],
            );
            assert_eq!(
                exit.outcome,
                if cancel {
                    Outcome::Threw
                } else {
                    Outcome::Returned(Some(0))
                }
            );
            assert_eq!(tint_change(exit).is_none(), restore);
            assert_eq!(ownership(exit).is_empty(), release && (!cancel || nested));
        }
    }
}

#[test]
fn normal_continuation_is_not_run_on_return() {
    let source =
        "{ saved=Tint; try { if (early) return 0; } finally { Tint=2; } Tint=saved; return 0; }";
    let paths = parse(source).unwrap().paths();
    let [normal, early] = paths.exits.as_slice() else {
        panic!()
    };
    assert_eq!(tint_change(normal), None);
    assert_eq!(tint_change(early), Some(site(source, "Tint=2;")));
    assert_ne!(normal.at, early.at);
}

#[test]
fn restoring_a_snapshot_in_the_wrong_order_is_not_preservation() {
    for (tail, changed) in [
        ("Tint=inner; Tint=saved;", false),
        ("Tint=saved; Tint=inner;", true),
        ("Tint=inner;", true),
    ] {
        let source = format!("{{ saved = Tint; Tint=2; inner=Tint; Tint=3; {tail} return 0; }}");
        let paths = parse(&source).unwrap().paths();
        assert_eq!(
            tint_change(&paths.exits[0]),
            changed.then(|| site(&source, "Tint=inner;"))
        );
    }
}

#[test]
fn repeat_tests_cannot_invent_an_unmatched_acquisition() {
    let source = "{ if (give) AcquireA(); if (give) ReleaseA(); return 0; }";
    let paths = parse(source).unwrap().paths();
    assert_eq!(paths.inventory(), Inventory::Complete);
    assert_eq!(paths.exits.len(), 2);
    assert!(paths.exits.iter().all(|exit| ownership(exit).is_empty()));
}

#[test]
fn distinct_acquisitions_and_exact_exit_span() {
    for (target, lost) in [("A", 8), ("B", 7)] {
        for pad in ["", "   "] {
            let source = format!("{{ AcquireA(); AcquireB(); Release{target}();{pad}return 0; }}");
            let paths = parse(&source).unwrap().paths();
            let exit = &paths.exits[0];
            assert_eq!(ownership(exit).into_keys().collect::<Vec<_>>(), [lost]);
            assert_eq!(exit.at, site(&source, "return 0;"));
        }
    }
}

#[test]
fn unresolved_calls_can_touch_other_state_and_replace_the_pending_return() {
    let source = "{ AcquireA(); try { return 0; } finally { if (cancel) Unknown(other); } }";
    let body = parse(source).unwrap();
    let paths = body.paths();
    assert_eq!(paths.inventory(), Inventory::Partial);
    let (index, gap) = paths.first_gap.unwrap();
    assert_eq!(gap, Gap::Opaque);
    assert!(
        matches!(body.nodes[index],lintpile_core::exits::Node::Opaque{at} if at==site(source,"Unknown(other);"))
    );
    let [known] = paths.exits.as_slice() else {
        panic!()
    };
    assert!(!known.choices["cancel"]);
    assert!(ownership(known).contains_key(&7));
    for invalid in [
        "{",
        "{if (Other()) Tint=2;}",
        "{try {} catch {}}",
        "{} {}",
        "#if A\n{}\n#endif",
    ] {
        assert!(parse(invalid).is_none());
    }
    for opaque in [
        "{while (true) {} }",
        "{Tint+=2;}",
        "{Tint=other;}",
        "{give=false;}",
        "{return Other();}",
    ] {
        assert_eq!(parse(opaque).unwrap().paths().exits.len(), 0);
    }
}

proptest::proptest! {
    #[test]
    fn arbitrary_fragments_keep_effective_exit_spans_in_bounds(source in "(?s).{0,128}") {
        let block=format!("{{ {source} }}");
        if let Some(body)=parse(&block) {
            for exit in body.paths().exits {assert!(block.get(exit.at.start..exit.at.end).is_some());}
        }
    }
}
