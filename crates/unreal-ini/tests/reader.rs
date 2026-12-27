use unreal_ini::{parse_unreal_ini, section_header, IniOp};

#[test]
fn ordered_operations_retain_their_original_bytes() {
    let records = [
        ("K=first", IniOp::Set, "first"),
        ("+K=é", IniOp::AddUnique, "é"),
        (".K=é", IniOp::AddAlways, "é"),
        ("-K=é", IniOp::Remove, "é"),
        ("!K=ClearArray", IniOp::Clear, "ClearArray"),
        (
            r#"K = (A=1,B=(URL="https://e"))  "#,
            IniOp::Set,
            r#"(A=1,B=(URL="https://e"))"#,
        ),
    ];
    for ending in ["\n", "\r\n"] {
        let mut text = [
            "\u{feff}  [Game] // header",
            "// K=ignored",
            "  ; note",
            "# note",
        ]
        .join(ending);
        let mut expected = Vec::new();
        for (line, op, value) in records {
            text.push_str(ending);
            text.push('\t');
            let start = text.len();
            text.push_str(line);
            expected.push((op, value, start..text.len()));
        }
        let parsed = parse_unreal_ini(&text);
        assert!(parsed.errors.is_empty());
        assert_eq!(parsed.entries.len(), expected.len());
        for (entry, (op, value, span)) in parsed.entries.iter().zip(expected) {
            assert_eq!(entry.section, "Game");
            assert_eq!(entry.key, "K");
            assert_eq!(entry.op, op);
            assert_eq!(entry.value, value);
            assert_eq!(entry.span, span);
        }
    }
}

#[test]
fn recover_without_reassigning_entries_to_the_wrong_section() {
    let text = "[A][B]\n[Bad\nK=1\n[]\nK=2\n[Game]\nK=3";
    let parsed = parse_unreal_ini(text);
    let errors: Vec<_> = parsed.errors.into_iter().map(|e| &text[e.span]).collect();
    assert_eq!(errors, ["[Bad", "[]"]);
    let entries: Vec<_> = parsed
        .entries
        .iter()
        .map(|e| (e.section.as_str(), e.value.as_str()))
        .collect();
    assert_eq!(entries, [("A][B", "1"), ("Game", "3")]);
}

#[test]
fn recognize_headers_even_without_assignments() {
    assert_eq!(section_header("  [ Game ] // note"), Some(" Game "));
    assert_eq!(section_header("[]"), Some(""));
    assert_eq!(section_header("[Game]junk"), None);
    assert_eq!(section_header("[Game] ; note"), None);
    assert_eq!(section_header(r#"["a//b"]"#), Some(r#""a//b""#));
}
