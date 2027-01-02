use ast_grep_language::{LanguageExt, SupportLang};
use lintpile_syntax::rust_decisions::Decisions;

fn add(index: &mut Decisions, path: &str, text: &str) -> bool {
    index.add(path, &SupportLang::Rust.ast_grep(text).root())
}

#[test]
fn preserves_receiver_relationship_and_exact_byte_spans() {
    let mut index = Decisions::default();
    let source = "fn café(){a.strip_prefix('π').unwrap_or(a);a.strip_prefix('π').unwrap_or(a);}";
    assert!(add(&mut index, "a", source));
    assert!(!add(&mut index, "a", source));
    assert!(!add(&mut index, "b", &format!("{source} fn bad(")));
    for (path, expr) in [
        ("b", "s.strip_prefix('π') /* here */ .unwrap_or(s)"),
        ("fallback", "s.strip_prefix('π').unwrap_or(a)"),
        ("value", "s.strip_prefix('v').unwrap_or(s)"),
        ("method", "s.strip_suffix('π').unwrap_or(s)"),
    ] {
        assert!(add(&mut index, path, &format!("fn f(){{{expr};}}")));
    }
    assert!(add(
        &mut index,
        "oracle",
        &format!("mod tests {{{source}}}")
    ));
    let groups = index.groups(2);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].len(), 2);
    assert_eq!(groups[0]["a"].len(), 2);
    assert!(groups[0].contains_key("b"));
    for span in &groups[0]["a"] {
        assert_eq!(
            &source[span.start..span.end],
            "a.strip_prefix('π').unwrap_or(a)"
        );
    }
}

#[test]
fn separates_shadowing_from_capture_and_counts_files_not_lines() {
    let mut index = Decisions::default();
    for (path, expr) in [
        (
            "first",
            "a.extension().is_some_and(|a| a.eq_ignore_ascii_case(\"md\"))",
        ),
        (
            "second",
            "b.extension().is_some_and(|v| v.eq_ignore_ascii_case(\"md\"))",
        ),
        (
            "capture",
            "c.extension().is_some_and(|x| c.eq_ignore_ascii_case(\"md\"))",
        ),
    ] {
        assert!(add(&mut index, path, &format!("fn f(){{{expr};{expr};}}")));
    }
    let groups = index.groups(2);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].keys().collect::<Vec<_>>(), ["first", "second"]);
}

#[test]
fn collapse_only_when_all_sites_are_nested() {
    for separate in [false, true] {
        let mut index = Decisions::default();
        let inner = "p.trim().strip_prefix('/').unwrap_or(p)";
        for path in ["a", "b"] {
            assert!(add(
                &mut index,
                path,
                &format!("fn f(){{{inner}.to_owned();}}")
            ));
        }
        if separate {
            assert!(add(&mut index, "c", &format!("fn f(){{{inner};}}")));
        }
        let groups = index.groups(2);
        assert_eq!(groups.len(), 1 + usize::from(separate));
        assert_eq!(groups[0].len(), 2 + usize::from(separate));
    }
}
