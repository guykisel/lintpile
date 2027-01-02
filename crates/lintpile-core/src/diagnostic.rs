use camino::Utf8PathBuf;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Severity level of a diagnostic finding.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Hint,
    Info,
    Warning,
    Error,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hint => "hint",
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

/// Semantic category of a rule, separating deterministic bugs from advisory code smells.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum RuleCategory {
    #[default]
    Correctness,
    Security,
    Hygiene,
    Architecture,
    Performance,
    Smell,
}

impl RuleCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Correctness => "correctness",
            Self::Security => "security",
            Self::Hygiene => "hygiene",
            Self::Architecture => "architecture",
            Self::Performance => "performance",
            Self::Smell => "smell",
        }
    }
}

/// Signal precision of a finding (lets CI gate on `high` while agents triage `medium`/`low`).
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    #[default]
    High,
}

impl Confidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// Byte offset range `[start, end)` within a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl From<Range<usize>> for Span {
    fn from(range: Range<usize>) -> Self {
        Self::new(range.start, range.end)
    }
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self {
            start,
            end: end.max(start),
        }
    }

    pub fn is_empty(self) -> bool {
        self.start == self.end
    }
}

/// 1-based line and column coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LineCol {
    pub line: usize,
    pub column: usize,
}

/// Precomputed byte offsets of line starts for fast offset -> line/column mapping.
#[derive(Debug, Clone)]
pub struct LineIndex {
    line_starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut line_starts = vec![0];
        for (idx, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(idx + 1);
            }
        }
        Self { line_starts }
    }

    /// Converts a byte offset into a 1-based `(line, column)` pair (columns in UTF-8 chars).
    pub fn line_col(&self, text: &str, offset: usize) -> LineCol {
        let mut clamped = offset.min(text.len());
        while clamped > 0 && !text.is_char_boundary(clamped) {
            clamped -= 1;
        }
        let line_idx = match self.line_starts.binary_search(&clamped) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line_idx];
        let col = text[line_start..clamped].chars().count() + 1;
        LineCol {
            line: line_idx + 1,
            column: col,
        }
    }

    /// Returns the text of a 1-based line without trailing `\r` or `\n`.
    pub fn line_text<'a>(&self, text: &'a str, line: usize) -> Option<&'a str> {
        let idx = line.checked_sub(1)?;
        let start = *self.line_starts.get(idx)?;
        let end = self.line_starts.get(idx + 1).copied().unwrap_or(text.len());
        let slice = &text[start..end];
        Some(slice.trim_end_matches(['\r', '\n']))
    }
}

/// Primary or secondary location of a diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub path: Utf8PathBuf,
    pub span: Option<Span>,
    pub line_col: Option<LineCol>,
}

impl Location {
    pub fn file(path: impl Into<Utf8PathBuf>) -> Self {
        Self {
            path: path.into(),
            span: None,
            line_col: None,
        }
    }

    #[must_use]
    pub fn with_span(mut self, span: Span, line_col: Option<LineCol>) -> Self {
        self.span = Some(span);
        self.line_col = line_col;
        self
    }
}

/// Additional location referenced by a diagnostic (e.g. colliding file or circular dependency).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelatedLocation {
    pub location: Location,
    pub message: String,
}

/// Safety classification for an automated fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum FixSafety {
    /// Guaranteed not to change intended program semantics.
    Safe,
    /// May alter behavior or require human review; only applied with `--unsafe-fixes`.
    Unsafe,
}

/// Single byte-range replacement within a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextEdit {
    pub span: Span,
    pub replacement: String,
}

impl TextEdit {
    /// Whether edits in one fix overlap, including insertions sharing a start.
    /// Checks only relative positions, not bounds or syntax in the source file.
    pub fn group_overlaps(edits: &[Self]) -> bool {
        let conflict = |a: Span, b: Span| a.end > b.start || a.start == b.start;
        // The planner already sorts edits. For unordered producers, sort only
        // the spans so reporting preserves the original replacement order.
        if edits.is_sorted_by_key(|edit| edit.span.start) {
            return edits
                .array_windows()
                .any(|[left, right]| conflict(left.span, right.span));
        }
        let mut spans: Vec<_> = edits.iter().map(|edit| edit.span).collect();
        spans.sort_unstable_by_key(|span| span.start);
        spans
            .array_windows()
            .any(|&[left, right]| conflict(left, right))
    }
}

/// Concrete automated fix attached to a diagnostic.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fix {
    pub message: String,
    pub safety: FixSafety,
    pub edits: Vec<TextEdit>,
}

/// Structured guidance for humans or AI agents when manual action is needed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Hint {
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs_url: Option<String>,
}

impl Hint {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            steps: Vec::new(),
            docs_url: None,
        }
    }

    #[must_use]
    pub fn with_steps<I, S>(mut self, steps: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.steps = steps.into_iter().map(Into::into).collect();
        self
    }
}

/// Why an individual proposal is not offered as a report action.
/// This is not a verdict on a batch of edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixWithheld {
    ByteSensitive,
    MissingSource,
    Unchanged,
    InvalidGroup,
    SyntaxRegression,
    ValidationLimit,
}

/// Standard diagnostic emitted by every lintpile linter and YAML rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub rule_id: String,
    pub linter: String,
    pub severity: Severity,
    #[serde(default)]
    pub category: RuleCategory,
    #[serde(default)]
    pub confidence: Confidence,
    pub message: String,
    pub location: Location,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<RelatedLocation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Original rule proposal. Use `offered_fix` for individual report actions.
    pub fix: Option<Fix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix_withheld: Option<FixWithheld>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<Hint>,
    pub fingerprint: String,
}

impl Diagnostic {
    pub fn new(
        rule_id: impl Into<String>,
        linter: impl Into<String>,
        severity: Severity,
        message: impl Into<String>,
        location: Location,
    ) -> Self {
        let rule_id = rule_id.into();
        let linter = linter.into();
        let message = message.into();
        let fingerprint = compute_fingerprint(&rule_id, location.path.as_str(), &message, None);
        Self {
            rule_id,
            linter,
            severity,
            category: RuleCategory::Correctness,
            confidence: Confidence::High,
            message,
            location,
            related: Vec::new(),
            fix: None,
            fix_withheld: None,
            hint: None,
            fingerprint,
        }
    }

    #[must_use]
    pub fn with_category(mut self, category: RuleCategory) -> Self {
        self.category = category;
        self
    }

    #[must_use]
    pub fn with_confidence(mut self, confidence: Confidence) -> Self {
        self.confidence = confidence;
        self
    }

    #[must_use]
    pub fn with_fix(mut self, fix: Fix) -> Self {
        self.fix = Some(fix);
        self.fix_withheld = None;
        self
    }

    /// A proposal not withheld by the engine. Check its safety label separately.
    /// Raw rule output has not been validated against the file.
    pub fn offered_fix(&self) -> Option<&Fix> {
        self.fix.as_ref().filter(|_| self.fix_withheld.is_none())
    }

    #[must_use]
    pub fn with_hint(mut self, hint: Hint) -> Self {
        self.hint = Some(hint);
        self
    }

    #[must_use]
    pub fn with_related(mut self, location: Location, message: impl Into<String>) -> Self {
        self.related.push(RelatedLocation {
            location,
            message: message.into(),
        });
        self
    }

    /// Recomputes the stable fingerprint incorporating source context (line-number independent).
    #[must_use]
    pub fn with_context_fingerprint(mut self, snippet: &str) -> Self {
        self.fingerprint = compute_fingerprint(
            &self.rule_id,
            self.location.path.as_str(),
            &self.message,
            Some(snippet),
        );
        self
    }
}

/// Computes a stable blake3 fingerprint independent of raw line numbers for baselines & SARIF.
pub fn compute_fingerprint(
    rule_id: &str,
    rel_path: &str,
    message: &str,
    context: Option<&str>,
) -> String {
    let normalized_path = rel_path.replace('\\', "/");
    let mut hasher = blake3::Hasher::new();
    hasher.update(rule_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(normalized_path.as_bytes());
    hasher.update(b"\0");
    if let Some(ctx) = context {
        hasher.update(ctx.trim().as_bytes());
    } else {
        hasher.update(message.as_bytes());
    }
    hasher.finalize().to_hex()[..16].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_ranges_keep_offsets_and_clamp_reversed_ends() {
        let text = "é🎮";
        let start = "é".len();
        let end = text.len();
        assert_eq!(Span::from(start..end), Span { start: 2, end: 6 });
        for range in [end..end, end..start] {
            assert_eq!(Span::from(range), Span { start: end, end });
        }
    }

    #[test]
    fn line_index_maps_offsets() {
        let src = "alpha\nbeta\r\ngamma";
        let idx = LineIndex::new(src);
        assert_eq!(idx.line_col(src, 0), LineCol { line: 1, column: 1 });
        assert_eq!(idx.line_col(src, 6), LineCol { line: 2, column: 1 });
        assert_eq!(idx.line_col(src, 8), LineCol { line: 2, column: 3 });
        assert_eq!(idx.line_text(src, 2), Some("beta"));
        assert_eq!(idx.line_text(src, 3), Some("gamma"));
    }

    #[test]
    fn line_index_rounds_inside_utf8_and_clamps_past_eof() {
        let text = "a\né\r\nz";
        let index = LineIndex::new(text);
        let expected = [
            (1, 1),
            (1, 2),
            (2, 1),
            (2, 1),
            (2, 2),
            (2, 3),
            (3, 1),
            (3, 2),
        ];
        for (offset, (line, column)) in expected.into_iter().enumerate() {
            assert_eq!(index.line_col(text, offset), LineCol { line, column });
        }
        assert_eq!(
            index.line_col(text, usize::MAX),
            LineCol { line: 3, column: 2 }
        );

        let text = "a🦀b";
        let index = LineIndex::new(text);
        for offset in 1..=4 {
            assert_eq!(index.line_col(text, offset), LineCol { line: 1, column: 2 });
        }
        assert_eq!(index.line_col(text, 5), LineCol { line: 1, column: 3 });
    }

    #[test]
    fn fingerprint_normalizes_path_separators() {
        let a = compute_fingerprint("files/no-bom", "src\\main.rs", "msg", Some("fn main()"));
        let b = compute_fingerprint("files/no-bom", "src/main.rs", "msg", Some("fn main()"));
        assert_eq!(a, b);
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    /// Check every usize offset on this fixed, seven-byte UTF-8 and CRLF example.
    /// Building the index scans seven bytes. A UTF-8 boundary is at most three
    /// bytes back. Include the final loop condition and keep unwinding checks on.
    #[kani::proof]
    #[kani::unwind(8)]
    fn prove_line_index_never_panics_and_is_one_based() {
        let text = "a\né\r\nz";
        let idx = LineIndex::new(text);
        let offset: usize = kani::any();
        let lc = idx.line_col(text, offset);
        assert!(lc.line >= 1);
        assert!(lc.column >= 1);
    }
}
