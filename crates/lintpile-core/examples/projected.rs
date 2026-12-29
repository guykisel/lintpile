//! Two readers supply provenance. Neither searches the host for the derived match.
use lintpile_core::{
    projection::{CopySegment, DerivedRange::Utf8Bytes, Projection},
    FileContext, Span,
};
use std::ops::Range;

/// A Markdown reader already selected one fence and stripped its indentation.
/// Each input range includes the original line ending, if present.
pub fn fence(file: &FileContext, lines: &[Range<usize>]) -> Option<Span> {
    let source = file.text()?;
    let mut code = String::new();
    let mut copies = Vec::new();
    for line in lines {
        copies.push(CopySegment {
            source: line.clone(),
            derived_start: code.len(),
        });
        code.push_str(source.get(line.clone())?);
    }
    let map = Projection::new(file, &code, copies).ok()?;
    let (at, call) = map.text().match_indices("debug()").next()?;
    map.project(file, Utf8Bytes(at..at + call.len())).ok()
}

/// Illustrative `BuildGraph` reader for one attribute containing only ordinary
/// text and `&quot;`. Don't generalize byte offsets to arbitrary XML decoding.
pub fn condition(file: &FileContext) -> Option<Span> {
    let source = file.text()?;
    let doc = roxmltree::Document::parse(source).ok()?;
    let attr = doc.root_element().attribute_node("If")?;
    let range = attr.range_value();
    let raw = source.get(range.clone())?;
    let mut copies = Vec::new();
    let mut start = range.start;
    let mut decoded = 0;
    for part in raw.split_inclusive("&quot;") {
        let text = part.strip_suffix("&quot;").unwrap_or(part);
        if text.contains(['&', '\r', '\n', '\t']) {
            return None;
        }
        if !text.is_empty() {
            copies.push(CopySegment {
                source: start..start + text.len(),
                derived_start: decoded,
            });
        }
        start += part.len();
        decoded += text.len() + usize::from(part != text);
    }
    let map = Projection::new(file, attr.value(), copies).ok()?;
    let (at, atom) = map.text().match_indices("false").next()?;
    map.project(file, Utf8Bytes(at..at + atom.len())).ok()
}

pub fn main() {
    let markdown = FileContext::from_bytes(
        "doc.md".into(),
        "doc.md".into(),
        b"  ```js\n  a\n  debug()\n  ```".to_vec(),
    );
    assert_eq!(fence(&markdown, &[10..12, 14..22]), Some(Span::new(14, 21)));
    let xml = FileContext::from_bytes(
        "build.xml".into(),
        "build.xml".into(),
        br#"<Node If="&quot;false&quot;"/>"#.to_vec(),
    );
    assert_eq!(condition(&xml), Some(Span::new(16, 21)));
}
