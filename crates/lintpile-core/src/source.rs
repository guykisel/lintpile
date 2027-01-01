use crate::Span;
use std::ops::Range;

/// An unchanged portion of a UTF-8 file. All spans refer to the original file,
/// even after taking nested slices. Not a mapping for decoded or rewritten text.
#[derive(Clone, Copy, Debug)]
pub struct SourceSlice<'a> {
    text: &'a str,
    start: usize,
}

impl<'a> SourceSlice<'a> {
    /// Start at byte zero. Pass the complete source, not an excerpt.
    pub fn new(text: &'a str) -> Self {
        Self { text, start: 0 }
    }

    pub fn text(self) -> &'a str {
        self.text
    }

    pub fn span(self) -> Span {
        Span::new(self.start, self.start + self.text.len())
    }

    /// Select a local byte range. Reject reversed, out-of-bounds and split-scalar ranges.
    pub fn get(self, range: Range<usize>) -> Option<Self> {
        let start = range.start;
        let text = self.text.get(range)?;
        Some(Self {
            text,
            start: self.start + start,
        })
    }

    /// First literal match, with the same empty-pattern semantics as `str::find`.
    pub fn find(self, needle: &str) -> Option<Self> {
        let start = self.text.find(needle)?;
        self.get(start..start + needle.len())
    }

    /// Physical lines, matching `LineIndex::line_text` trimming. LF separates
    /// records; trailing CRs are excluded. A final LF adds no extra record.
    pub fn lines(self) -> impl Iterator<Item = Self> {
        let mut start = self.start;
        self.text.split_inclusive('\n').map(move |raw| {
            let line = Self {
                text: raw.trim_end_matches(['\r', '\n']),
                start,
            };
            start += raw.len();
            line
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_matches_keep_the_selected_occurrence() {
        let file = SourceSlice::new("key\r\n\nλ key key\r\n");
        let mut lines = file.get(5..18).unwrap().lines();
        assert_eq!(lines.next().unwrap().span(), Span::new(5, 5));
        let line = lines.next().unwrap();
        assert_eq!(line.text(), "λ key key");
        assert_eq!(line.find("key").unwrap().span(), Span::new(9, 12));
        assert_eq!(line.get(7..10).unwrap().span(), Span::new(13, 16));
        assert!(lines.next().is_none());
        assert!(line.find("Key").is_none());
        assert!(line.get(1..2).is_none());
        assert!(line.get(0..11).is_none());
        assert!(line.get(usize::MAX..usize::MAX).is_none());
    }

    #[test]
    fn line_contents_agree_with_index_without_normalizing_offsets() {
        for (text, starts) in [
            ("", &[][..]),
            ("\n", &[0]),
            ("a\rb\r\r\n\r\nlast", &[0, 6, 8]),
            ("é\r", &[0]),
        ] {
            let index = crate::LineIndex::new(text);
            let lines = SourceSlice::new(text).lines();
            let actual: Vec<_> = lines
                .enumerate()
                .map(|(i, line)| {
                    assert_eq!(index.line_text(text, i + 1), Some(line.text()));
                    line.span().start
                })
                .collect();
            assert_eq!(actual, starts);
        }
    }
}
