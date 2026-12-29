#[path = "../examples/projected.rs"]
mod readers;
use lintpile_core::{
    projection::{
        CopySegment,
        DerivedRange::{Utf16Units, Utf8Bytes},
        Projection,
        ProjectionError::{
            Ambiguous, Discontinuous, InvalidRange, NotCopied, UnsupportedUnit, WrongSnapshot,
        },
    },
    FileContext, Span,
};
use std::ops::Range;

fn file(text: &str) -> FileContext {
    FileContext::from_bytes("host".into(), "host".into(), text.as_bytes().to_vec())
}
fn copy(source: Range<usize>, derived_start: usize) -> CopySegment {
    CopySegment {
        source,
        derived_start,
    }
}

#[test]
fn readers_select_the_right_occurrence_not_a_plausible_offset() {
    readers::main();
    let doc = file("debug()\r\n  ```js\r\n  🦀\r\n  debug()\r\n  ```");
    let actual = readers::fence(&doc, &[20..26, 28..37]).unwrap();
    assert_eq!(actual, Span::new(28, 35));
    assert_ne!(doc.snippet(Span::new(26, 33)), Some("debug()"));
    let xml = file(r#"<Node Text="false" If="&quot;false&quot;"/>"#);
    let actual = readers::condition(&xml).unwrap();
    assert_eq!(actual, Span::new(29, 34));
    assert_eq!(xml.snippet(Span::new(24, 29)), Some("quot;"));
    assert_eq!(
        readers::condition(&file(r#"<Node If="&#102;&#97;&#108;&#115;&#101;"/>"#)),
        None
    );
}

#[test]
fn boundaries_units_and_snapshot_are_checked() {
    let doc = file("🦀a--b");
    let map = Projection::new(&doc, "🦀ab", [copy(0..4, 0), copy(4..5, 4), copy(7..8, 5)]).unwrap();
    for (range, result) in [
        (0..0, Ok(Span::new(0, 0))),
        (0..5, Ok(Span::new(0, 5))),
        (4..4, Ok(Span::new(4, 4))),
        (4..6, Err(Discontinuous)),
        (5..5, Err(Ambiguous)),
        (5..6, Ok(Span::new(7, 8))),
        (6..6, Ok(Span::new(8, 8))),
        (1..4, Err(InvalidRange)),
        (0..usize::MAX, Err(InvalidRange)),
    ] {
        assert_eq!(map.project(&doc, Utf8Bytes(range)), result);
    }
    assert_eq!(map.project(&doc, Utf16Units(0..4)), Err(UnsupportedUnit));
    for other in [doc.clone(), file("🦀a++b")] {
        assert_eq!(map.project(&other, Utf8Bytes(5..6)), Err(WrongSnapshot));
    }
    let xml = file("&quot;a");
    let map = Projection::new(&xml, "\"a", [copy(6..7, 1)]).unwrap();
    assert_eq!(map.project(&xml, Utf8Bytes(0..1)), Err(NotCopied));
    assert_eq!(map.project(&xml, Utf8Bytes(1..2)), Ok(Span::new(6, 7)));
}

#[test]
fn reject_bad_provenance_before_lookup() {
    let doc = file("aa🦀");
    let reversed = Range { start: 2, end: 1 };
    assert_eq!(
        Projection::new(&doc, "aa", [copy(reversed, 0)]).unwrap_err(),
        InvalidRange
    );
    for segment in [
        copy(1..1, 0),
        copy(0..1, usize::MAX),
        copy(0..3, 0),
        copy(0..1, 2),
        copy(0..7, 0),
    ] {
        assert_eq!(
            Projection::new(&doc, "aa🦀", [segment]).unwrap_err(),
            InvalidRange
        );
    }
    assert_eq!(
        Projection::new(&doc, "b", [copy(0..1, 0)]).unwrap_err(),
        NotCopied
    );
    for copies in [
        [copy(0..2, 0), copy(1..2, 0)],
        [copy(1..2, 0), copy(0..2, 0)],
    ] {
        assert_eq!(Projection::new(&doc, "aa", copies).unwrap_err(), Ambiguous);
    }
}

#[test]
fn every_nonempty_query_agrees_with_a_byte_origin_table() {
    // Each byte is omitted, copied, or transformed. Repeated text gives no
    // clue which occurrence the reader selected. Split even adjacent copies.
    let source = "aaaaaa";
    let doc = file(source);
    for mut choices in 0..3_usize.pow(6) {
        let mut text = String::new();
        let mut origins = Vec::new();
        let mut copies = Vec::new();
        for i in 0..source.len() {
            let action = choices % 3;
            choices /= 3;
            if action == 0 {
                continue;
            }
            if action == 1 {
                copies.push(copy(i..i + 1, text.len()));
            }
            origins.push((action == 1).then_some(i));
            text.push('a');
        }
        let map = Projection::new(&doc, &text, copies).unwrap();
        for start in 0..text.len() {
            for end in start + 1..=text.len() {
                let expected = origins[start].and_then(|base| {
                    origins[start..end]
                        .iter()
                        .copied()
                        .eq((base..base + (end - start)).map(Some))
                        .then(|| Span::new(base, base + (end - start)))
                });
                assert_eq!(
                    map.project(&doc, Utf8Bytes(start..end)).ok(),
                    expected,
                    "{origins:?} {start}..{end}"
                );
            }
        }
    }
}
