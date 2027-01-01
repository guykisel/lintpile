//! Project copied UTF-8 byte ranges back into one immutable file snapshot.
//! A reader supplies provenance, not just equal text. Never infer it by search.
use crate::{FileContext, Span};
use std::ops::Range;

/// The reader copied this source range verbatim to `derived_start` (bytes).
#[derive(Clone, Debug)]
pub struct CopySegment {
    pub source: Range<usize>,
    pub derived_start: usize,
}

/// Half-open positions reported by a downstream analyzer. Do not cast a
/// character index, logical record number or UTF-16 offset to a byte offset.
pub enum DerivedRange {
    Utf8Bytes(Range<usize>),
    Utf16Units(Range<usize>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProjectionError {
    WrongSnapshot,
    UnsupportedUnit,
    InvalidRange,
    NotCopied,
    Ambiguous,
    Discontinuous,
}

/// A partial map. Omit decoded entities and other transformed regions.
/// Adjacent copies coalesce only if adjacent in **both** coordinate spaces.
/// Construction takes ordered segments in linear time; queries use binary search.
#[derive(Debug)]
pub struct Projection<'a> {
    file: &'a FileContext,
    derived: &'a str,
    runs: Vec<CopySegment>,
}

impl CopySegment {
    // Checked during construction, including after coalescing (the new end
    // is exactly the end of the next validated segment).
    fn end(&self) -> usize {
        self.derived_start + self.source.len()
    }
}

impl<'a> Projection<'a> {
    /// Validate every copy against both texts. Empty segments are not anchors.
    /// Reject overlapping or out-of-order input rather than choosing a winner.
    pub fn new(
        file: &'a FileContext,
        derived: &'a str,
        copies: impl IntoIterator<Item = CopySegment>,
    ) -> Result<Self, ProjectionError> {
        use ProjectionError::{Ambiguous, InvalidRange, NotCopied};
        let source = file.text().ok_or(NotCopied)?;
        let mut runs: Vec<CopySegment> = Vec::new();
        for copy in copies {
            let original = source
                .get(copy.source.clone())
                .filter(|s| !s.is_empty())
                .ok_or(InvalidRange)?;
            let end = copy
                .derived_start
                .checked_add(original.len())
                .ok_or(InvalidRange)?;
            if derived.get(copy.derived_start..end).ok_or(InvalidRange)? != original {
                return Err(NotCopied);
            }
            if let Some(last) = runs.last_mut() {
                if copy.derived_start < last.end() {
                    return Err(Ambiguous);
                }
                if copy.derived_start == last.end() && copy.source.start == last.source.end {
                    last.source.end = copy.source.end;
                    continue;
                }
            }
            runs.push(copy);
        }
        Ok(Self {
            file,
            derived,
            runs,
        })
    }

    /// Require the original context, not another file or revision with equal
    /// snippets. Analyze `text()` from this map. A span does not authorize edits.
    pub fn project(
        &self,
        file: &FileContext,
        range: DerivedRange,
    ) -> Result<Span, ProjectionError> {
        use ProjectionError::{
            Ambiguous, Discontinuous, InvalidRange, NotCopied, UnsupportedUnit, WrongSnapshot,
        };
        if !std::ptr::eq(self.file, file) {
            return Err(WrongSnapshot);
        }
        let DerivedRange::Utf8Bytes(bytes) = range else {
            return Err(UnsupportedUnit);
        };
        self.derived.get(bytes.clone()).ok_or(InvalidRange)?;
        let i = self
            .runs
            .partition_point(|run| run.derived_start <= bytes.start);
        let Some(run) = self.runs[..i].last() else {
            return Err(NotCopied);
        };
        if bytes.is_empty()
            && bytes.start == run.derived_start
            && i > 1
            && self.runs[i - 2].end() == bytes.start
        {
            return Err(Ambiguous);
        }
        if bytes.start > run.end() || (bytes.start == run.end() && !bytes.is_empty()) {
            return Err(NotCopied);
        }
        if bytes.end > run.end() {
            return Err(Discontinuous);
        }
        let start = run.source.start + (bytes.start - run.derived_start);
        Ok(Span::new(start, start + bytes.len()))
    }

    pub fn text(&self) -> &'a str {
        self.derived
    }
}
