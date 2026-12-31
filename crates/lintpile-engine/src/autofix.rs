use std::collections::{BTreeMap, HashMap, VecDeque};

use camino::{Utf8Path, Utf8PathBuf};
use lintpile_core::{
    Baseline, Diagnostic, FileContext, FileMetadata, FixSafety, FixWithheld, Linter,
    LintpileConfig, TextEdit,
};
use serde::Serialize;
use tracing::{debug, info_span};

/// Default upper bound on fix passes per file to guarantee termination (Ruff pattern).
pub const DEFAULT_MAX_FIX_PASSES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FixReason {
    UnsafeFix,
    OverlappingEdits,
    InvalidEdit,
    SyntaxRegression,
    Oscillation,
    PassLimit,
    SourceChanged,
    ReadFailed,
    ReadOnly,
    PreparationFailed,
    WriteFailed,
    PreviewUnavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FixAction {
    Skipped,
    Deferred,
    Refused,
}

#[derive(Debug, Clone, Serialize)]
pub struct FixNotice {
    pub file: Utf8PathBuf,
    pub action: FixAction,
    pub reason: FixReason,
    pub pass: Option<usize>,
    pub rule_ids: Vec<String>,
    pub message: String,
}

impl FixNotice {
    pub(crate) fn refused(file: &Utf8Path, reason: FixReason, message: impl Into<String>) -> Self {
        Self {
            file: file.to_owned(),
            action: FixAction::Refused,
            reason,
            pass: None,
            rule_ids: Vec::new(),
            message: message.into(),
        }
    }
}

/// Result of running the bounded multi-pass autofix convergence loop on a single file.
#[derive(Debug, Clone)]
pub struct FileConvergenceResult {
    pub final_bytes: Vec<u8>,
    pub changed: bool,
    pub edits_applied: usize,
    pub passes: usize,
    pub converged: bool,
    pub oscillated: bool,
    pub notices: Vec<FixNotice>,
}

/// Filters and sorts byte-span edits so the returned list is strictly in-bounds, sorted by
/// `(start, end)`, and pairwise non-overlapping.
pub fn resolve_non_overlapping_edits(edits: &[TextEdit], byte_len: usize) -> Vec<TextEdit> {
    let mut valid: Vec<TextEdit> = edits
        .iter()
        .filter(|e| e.span.start <= e.span.end && e.span.end <= byte_len)
        .cloned()
        .collect();
    valid.sort_by_key(|e| (e.span.start, e.span.end));

    let mut non_overlapping = Vec::with_capacity(valid.len());
    let mut cursor = 0usize;
    for edit in valid {
        if edit.span.start < cursor {
            continue;
        }
        cursor = edit.span.end;
        non_overlapping.push(edit);
    }
    non_overlapping
}

/// Applies a set of (potentially overlapping/unsorted) byte-span edits safely to `original`.
/// Guaranteed never to panic or produce out-of-bounds splices.
pub fn apply_edits_to_bytes(original: &[u8], edits: &[TextEdit]) -> (Vec<u8>, usize) {
    let resolved = resolve_non_overlapping_edits(edits, original.len());
    if resolved.is_empty() {
        return (original.to_vec(), 0);
    }
    let count = resolved.len();
    let mut updated = original.to_vec();
    for edit in resolved.into_iter().rev() {
        updated.splice(
            edit.span.start..edit.span.end,
            edit.replacement.into_bytes(),
        );
    }
    (updated, count)
}

/// Runs Ruff-style bounded multi-pass autofix convergence on a single file in memory.
///
/// Stops when:
/// - No applicable fixes remain (fixed point reached, `converged = true`),
/// - A previously seen content hash repeats (fix oscillation detected, `oscillated = true`), or
/// - `max_passes` iterations complete (`converged = false`).
#[allow(clippy::too_many_arguments)]
pub fn converge_file_fixes(
    abs_path: &Utf8Path,
    rel_path: &Utf8Path,
    initial_bytes: Vec<u8>,
    metadata: &FileMetadata,
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
    allow_unsafe: bool,
    max_passes: usize,
) -> FileConvergenceResult {
    converge_with_baseline(
        abs_path,
        rel_path,
        initial_bytes,
        metadata,
        linters,
        config,
        allow_unsafe,
        max_passes,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn converge_with_baseline(
    abs_path: &Utf8Path,
    rel_path: &Utf8Path,
    initial_bytes: Vec<u8>,
    metadata: &FileMetadata,
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
    allow_unsafe: bool,
    max_passes: usize,
    baseline: Option<&Baseline>,
) -> FileConvergenceResult {
    let _span = info_span!("lintpile::autofix_converge", path = %rel_path).entered();
    let cap = max_passes.max(1);
    let mut current = initial_bytes;
    let mut seen_hashes = HashMap::from([(blake3::hash(&current), 0)]);
    let mut trace = PassTrace::default();

    let mut result = FileConvergenceResult {
        final_bytes: Vec::new(),
        changed: false,
        edits_applied: 0,
        passes: 0,
        converged: false,
        oscillated: false,
        notices: Vec::new(),
    };
    for pass in 1..=cap {
        let mut meta = metadata.clone();
        meta.size = current.len() as u64;
        let ctx = FileContext::from_bytes_with_meta(
            abs_path.to_path_buf(),
            rel_path.to_path_buf(),
            current.clone(),
            meta,
        );
        let mut plan = PassPlan {
            file: rel_path,
            pass,
            notices: &mut result.notices,
            rules: Vec::new(),
        };
        let Some(edits) =
            collect_pass_edits(&ctx, linters, config, allow_unsafe, baseline, &mut plan)
        else {
            break;
        };
        let (next, applied) = apply_edits_to_bytes(&current, &edits);
        if next == current {
            result.converged = true;
            break;
        }
        if !accepts_rewrite(&ctx, &next, linters, config) {
            plan.refuse(
                FixReason::SyntaxRegression,
                "Rewrite introduces a syntax error",
            );
            break;
        }
        result.passes = pass;
        result.edits_applied += applied;
        result.changed = true;
        trace.record(pass, &plan.rules);
        if let Some(previous) = seen_hashes.insert(blake3::hash(&next), pass) {
            result.oscillated = true;
            plan.refuse(FixReason::Oscillation, &trace.oscillation(previous));
            break;
        }
        debug!(path = %rel_path, pass, applied, "autofix pass applied edits");
        current = next;
        if pass == cap {
            plan.refuse(
                FixReason::PassLimit,
                "Reached the fix pass limit before convergence",
            );
        }
    }
    result.final_bytes = current;
    result
}

/// Keep the normal CLI pass window even when a library caller sets a larger cap.
#[derive(Default)]
struct PassTrace(VecDeque<(usize, String)>);

impl PassTrace {
    fn record(&mut self, pass: usize, rules: &[String]) {
        if self.0.len() == DEFAULT_MAX_FIX_PASSES {
            self.0.pop_front();
        }
        // Keep the refusal readable when a pass selects many project-defined rules.
        let mut entry = format!("{pass}: ");
        for (index, rule) in rules.iter().enumerate() {
            if index > 0 {
                entry.push_str(", ");
            }
            if entry.len() + rule.len() > 256 {
                entry.push_str("...");
                break;
            }
            entry.push_str(rule);
        }
        self.0.push_back((pass, entry));
    }

    fn oscillation(&self, previous: usize) -> String {
        let state = if previous == 0 {
            "initial state".to_owned()
        } else {
            format!("state after pass {previous}")
        };
        let mut message = format!("Rewrite returns to {state}; selected rules by pass: ");
        if self.0.front().is_some_and(|(pass, _)| *pass > previous + 1) {
            message.push_str("...; ");
        }
        let entries: Vec<_> = self
            .0
            .iter()
            .filter(|(pass, _)| *pass > previous)
            .map(|(_, entry)| entry.as_str())
            .collect();
        message.push_str(&entries.join("; "));
        message
    }
}

struct PassPlan<'a> {
    file: &'a Utf8Path,
    pass: usize,
    notices: &'a mut Vec<FixNotice>,
    rules: Vec<String>,
}

impl PassPlan<'_> {
    fn record(&mut self, action: FixAction, reason: FixReason, rules: Vec<String>, message: &str) {
        self.notices.push(FixNotice {
            file: self.file.to_owned(),
            pass: Some(self.pass),
            action,
            reason,
            rule_ids: rules,
            message: message.to_owned(),
        });
    }

    fn refuse(self, reason: FixReason, message: &str) {
        let mut notice = FixNotice::refused(self.file, reason, message);
        notice.pass = Some(self.pass);
        notice.rule_ids = self.rules;
        self.notices.push(notice);
    }
}

fn collect_pass_edits(
    ctx: &FileContext,
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
    allow_unsafe: bool,
    baseline: Option<&Baseline>,
    plan: &mut PassPlan<'_>,
) -> Option<Vec<TextEdit>> {
    let suppressions = super::suppressions(ctx, linters, config);
    let raw = linters
        .iter()
        .flat_map(|l| l.check_file(ctx, config))
        .collect();
    let (mut kept, _) = super::filter_diagnostics(raw, config, suppressions.as_ref());
    if let Some(base) = baseline {
        base.filter(&mut kept);
    }
    let mut groups = Vec::new();
    let mut skipped = std::collections::BTreeSet::new();
    for diagnostic in kept {
        if let Some(fix) = diagnostic.fix {
            if allow_unsafe || fix.safety == FixSafety::Safe {
                groups.push((diagnostic.rule_id, fix.edits));
            } else {
                skipped.insert(diagnostic.rule_id);
            }
        }
    }
    if !skipped.is_empty() {
        plan.record(
            FixAction::Skipped,
            FixReason::UnsafeFix,
            skipped.into_iter().collect(),
            "Unsafe fixes require --unsafe-fixes",
        );
    }
    select_groups(ctx, groups, plan)
}

fn valid_edit_range(span: lintpile_core::Span, len: usize, text: Option<&str>) -> bool {
    span.start <= span.end
        && span.end <= len
        && text.is_none_or(|s| s.get(span.start..span.end).is_some())
}

/// Compare the spliced bytes of a validated, sorted group without copying the file.
fn preserves_bytes(original: &[u8], group: &[TextEdit]) -> bool {
    let Some(first) = group.first() else {
        return true;
    };
    let mut remaining = &original[first.span.start..];
    let mut cursor = first.span.start;
    for edit in group {
        let gap = &original[cursor..edit.span.start];
        let Some(rest) = remaining
            .strip_prefix(gap)
            .and_then(|bytes| bytes.strip_prefix(edit.replacement.as_bytes()))
        else {
            return false;
        };
        remaining = rest;
        cursor = edit.span.end;
    }
    remaining.len() == original.len() - cursor
}

/// Sort and validate a single fix before comparing its net effect on the input.
/// This does not decide which of several competing fixes will be applied.
pub(crate) fn group_changes_bytes(
    ctx: &FileContext,
    group: &mut [TextEdit],
) -> Result<bool, (FixReason, &'static str)> {
    group.sort_by_key(|e| e.span.start);
    if group
        .iter()
        .any(|e| !valid_edit_range(e.span, ctx.bytes.len(), ctx.text()))
    {
        return Err((
            FixReason::InvalidEdit,
            "Invalid byte range or UTF-8 boundary",
        ));
    }
    if TextEdit::group_overlaps(group) {
        return Err((
            FixReason::OverlappingEdits,
            "Edits within a single fix overlap",
        ));
    }
    Ok(!preserves_bytes(&ctx.bytes, group))
}

fn accepts_rewrite(
    ctx: &FileContext,
    next: &[u8],
    linters: &[Box<dyn Linter>],
    config: &LintpileConfig,
) -> bool {
    ctx.text().is_none()
        || std::str::from_utf8(next).is_ok_and(|after| {
            linters
                .iter()
                .all(|l| l.accepts_rewrite(ctx, after, config))
        })
}

// Charge attempted validations, including rejected ones. Large files can
// exhaust the byte budget before the per-file parse limit.
struct ValidationBudget {
    attempts: usize,
    bytes: usize,
}

impl ValidationBudget {
    fn reserve(&mut self, source_len: usize, group: &[TextEdit]) -> bool {
        let cost = group
            .iter()
            .fold(source_len, |n, e| n.saturating_add(e.replacement.len()));
        if self.attempts == 0 || cost > self.bytes {
            return false;
        }
        self.attempts -= 1;
        self.bytes -= cost;
        true
    }
}

/// Assess independently selectable results on the exact bytes the rule saw.
/// Preserve raw proposals (including edit order) for authors and batch planning.
pub(super) fn assess_proposals(
    source: Option<&FileContext>,
    config: &LintpileConfig,
    linters: &[Box<dyn Linter>],
    diagnostics: &mut [Diagnostic],
) {
    let mut budget = ValidationBudget {
        attempts: 8,
        bytes: 16 * 1024 * 1024,
    };
    for diag in diagnostics {
        let Some(fix) = &diag.fix else { continue };
        let Some(ctx) = source.filter(|file| file.rel_path == diag.location.path) else {
            diag.fix_withheld = Some(FixWithheld::MissingSource);
            continue;
        };
        let mut group = fix.edits.clone();
        diag.fix_withheld = match group_changes_bytes(ctx, &mut group) {
            Err(_) => Some(FixWithheld::InvalidGroup),
            Ok(false) => Some(FixWithheld::Unchanged),
            Ok(true) if fix.safety == FixSafety::Unsafe || ctx.text().is_none() => None,
            Ok(true) if !budget.reserve(ctx.bytes.len(), &group) => {
                Some(FixWithheld::ValidationLimit)
            }
            Ok(true) => {
                let (next, _) = apply_edits_to_bytes(&ctx.bytes, &group);
                (!accepts_rewrite(ctx, &next, linters, config))
                    .then_some(FixWithheld::SyntaxRegression)
            }
        };
    }
}

/// Reject malformed groups. Defer a whole competing fix to the next pass.
fn select_groups(
    ctx: &FileContext,
    groups: impl IntoIterator<Item = (String, Vec<TextEdit>)>,
    plan: &mut PassPlan<'_>,
) -> Option<Vec<TextEdit>> {
    let mut selected = BTreeMap::<usize, TextEdit>::new();
    for (rule, mut group) in groups {
        match group_changes_bytes(ctx, &mut group) {
            Ok(true) => {}
            // A no-op must not defer a real fix and then end the pass as converged.
            Ok(false) => continue,
            Err((reason, message)) => {
                plan.record(FixAction::Refused, reason, vec![rule], message);
                return None;
            }
        }
        if group.iter().any(|e| {
            let span = e.span;
            selected.contains_key(&span.start)
                || selected
                    .range(..span.end)
                    .next_back()
                    .is_some_and(|(_, other)| {
                        other.span.end > span.start || other.span.start >= span.start
                    })
        }) {
            plan.record(
                FixAction::Deferred,
                FixReason::OverlappingEdits,
                vec![rule],
                "Competing fix overlaps a selected edit. Recheck on the next pass",
            );
            continue;
        }
        if !plan.rules.contains(&rule) {
            plan.rules.push(rule);
        }
        selected.extend(group.into_iter().map(|edit| (edit.span.start, edit)));
    }
    Some(selected.into_values().collect())
}

#[cfg(test)]
mod proptests {

    use lintpile_core::Span;
    use lintpile_files::FilesLinter;
    use proptest::prelude::*;

    use super::*;

    fn select_groups(
        ctx: &FileContext,
        groups: impl IntoIterator<Item = Vec<TextEdit>>,
    ) -> Option<Vec<TextEdit>> {
        super::select_groups(
            ctx,
            groups.into_iter().map(|g| ("test".into(), g)),
            &mut PassPlan {
                file: Utf8Path::new("x"),
                pass: 1,
                notices: &mut vec![],
                rules: vec![],
            },
        )
    }

    fn arb_edit(max_len: usize) -> impl Strategy<Value = TextEdit> {
        (0..=max_len + 4, 0..=max_len + 4, "[a-z\n ]{0,4}").prop_map(|(a, b, repl)| TextEdit {
            span: Span::new(a.min(b), a.max(b)),
            replacement: repl,
        })
    }

    #[test]
    fn oscillation_trace_bounds_long_histories_and_rule_lists() {
        let mut trace = PassTrace::default();
        for pass in 1..=DEFAULT_MAX_FIX_PASSES + 1 {
            trace.record(pass, &["demo".into(), "x".repeat(300)]);
        }
        let message = trace.oscillation(0);
        assert!(message.contains("by pass: ...; 2: demo, ..."));
        assert!(!message.contains("xxx"));
    }

    #[test]
    fn only_byte_changing_groups_reserve_spans() {
        let ctx = FileContext::from_bytes("x".into(), "x".into(), b"abcd".to_vec());
        let edit = |a, b, text: &str| TextEdit {
            span: Span::new(a, b),
            replacement: text.into(),
        };
        let real = vec![edit(0, 1, "X")];
        // Even a deletion and reinsertion can leave the whole group unchanged.
        let same = vec![edit(1, 1, "a"), edit(0, 1, "")];
        assert_eq!(select_groups(&ctx, [same, real.clone()]).unwrap(), real);
        let mixed = vec![edit(0, 1, "a"), edit(3, 4, "Y")];
        assert_eq!(select_groups(&ctx, [mixed.clone(), real]).unwrap(), mixed);
        assert!(select_groups(&ctx, [vec![edit(0, 2, "ab"), edit(1, 2, "b")]]).is_none());
    }

    #[test]
    fn validation_charges_source_and_all_inserted_bytes() {
        let group = [0, 1].map(|i| TextEdit {
            span: Span::new(i, i),
            replacement: "é".into(),
        });
        let mut budget = ValidationBudget {
            attempts: 3,
            bytes: 12,
        };
        assert!(!budget.reserve(9, &group));
        assert!(budget.reserve(2, &group));
        assert!(budget.reserve(2, &group));
        assert!(!budget.reserve(1, &group));
    }

    #[test]
    fn report_eligibility_preserves_raw_groups_and_limits_validation() {
        use lintpile_core::{Fix, Location, Severity};

        let ctx = FileContext::from_bytes("x".into(), "x".into(), b"abcd".to_vec());
        let edit = |a, b, text: &str| TextEdit {
            span: Span::new(a, b),
            replacement: text.into(),
        };
        let proposal = |edits| {
            Diagnostic::new(
                "test/edit",
                "test",
                Severity::Warning,
                "edit",
                Location::file("x"),
            )
            .with_fix(Fix {
                message: "edit".into(),
                safety: FixSafety::Safe,
                edits,
            })
        };
        let net_zero = proposal(vec![edit(1, 1, "a"), edit(0, 1, "")]);
        let mixed = proposal(vec![edit(3, 4, "Y"), edit(0, 1, "a")]);
        let invalid = proposal(vec![edit(0, 2, "ab"), edit(1, 2, "b")]);
        let mut hits = vec![net_zero.clone(), invalid];
        hits.extend(vec![mixed.clone(); 9]);
        let config = LintpileConfig::default();
        assess_proposals(Some(&ctx), &config, &[], &mut hits);
        assert_eq!(hits[0].fix, net_zero.fix);
        assert_eq!(hits[0].fix_withheld, Some(FixWithheld::Unchanged));
        assert_eq!(hits[1].fix_withheld, Some(FixWithheld::InvalidGroup));
        assert_eq!(hits[9].offered_fix(), mixed.fix.as_ref());
        assert_eq!(hits[10].fix_withheld, Some(FixWithheld::ValidationLimit));
        assert_eq!(hits.iter().filter(|d| d.offered_fix().is_some()).count(), 8);
        assess_proposals(None, &config, &[], &mut hits);
        assert!(hits
            .iter()
            .all(|d| d.fix_withheld == Some(FixWithheld::MissingSource)));
    }

    #[test]
    fn competing_edit_groups_are_indivisible() {
        let ctx = FileContext::from_bytes("x".into(), "x".into(), b"abcd".to_vec());
        let edit = |a, b| TextEdit {
            span: Span::new(a, b),
            replacement: "X".into(),
        };
        let selected =
            select_groups(&ctx, [vec![edit(0, 2)], vec![edit(1, 2), edit(3, 4)]]).unwrap();
        assert_eq!(selected, vec![edit(0, 2)]);
        assert!(select_groups(&ctx, [vec![edit(0, 1), edit(3, 5)]]).is_none());
    }

    proptest! {
        #[test]
        fn edit_groups_preserve_utf8_boundaries(start in 0usize..8, end in 0usize..8) {
            let original = "aé日";
            let ctx = FileContext::from_bytes("file".into(),"file".into(),original.as_bytes().to_vec());
            let edit = TextEdit { span: Span { start, end }, replacement:"x".into() };
            let selected = select_groups(&ctx,[vec![edit]]);
            prop_assert_eq!(selected.is_some(), original.get(start..end).is_some());
        }

        #[test]
        fn resolve_edits_is_sorted_in_bounds_and_non_overlapping(
            byte_len in 0usize..128,
            edits in prop::collection::vec(arb_edit(128), 0..25),
        ) {
            let resolved = resolve_non_overlapping_edits(&edits, byte_len);
            let mut prev_end = 0usize;
            for edit in &resolved {
                prop_assert!(edit.span.start <= edit.span.end);
                prop_assert!(edit.span.end <= byte_len);
                prop_assert!(edit.span.start >= prev_end);
                prev_end = edit.span.end;
            }
        }

        #[test]
        fn apply_edits_never_panics_on_arbitrary_bytes(
            original in prop::collection::vec(any::<u8>(), 0..128),
            edits in prop::collection::vec(arb_edit(128), 0..25),
        ) {
            let (_updated, _count) = apply_edits_to_bytes(&original, &edits);
        }

        #[test]
        fn file_hygiene_requires_opt_in_and_converges(
            raw in prop::collection::vec(any::<u8>(), 0..256),
        ) {
            let linters: Vec<Box<dyn Linter>> = vec![Box::new(FilesLinter::new())];
            let cfg = LintpileConfig::default();
            let path = Utf8PathBuf::from("src/fuzz.txt");

            // 1. Check invariant: every emitted span is strictly within bounds.
            let ctx = FileContext::from_bytes(path.clone(), path.clone(), raw.clone());
            for diag in linters[0].check_file(&ctx, &cfg) {
                if let Some(span) = diag.location.span {
                    prop_assert!(span.start <= span.end);
                    prop_assert!(span.end <= raw.len());
                }
                if let Some(fix) = diag.fix {
                    prop_assert_eq!(fix.safety, FixSafety::Unsafe);
                    for edit in fix.edits {
                        prop_assert!(edit.span.start <= edit.span.end);
                        prop_assert!(edit.span.end <= raw.len());
                    }
                }
            }

            // 2. Convergence + idempotence invariant: fix(fix(x)) == fix(x)
            let meta = FileMetadata {
                size: raw.len() as u64,
                ..FileMetadata::default()
            };
            let first = converge_file_fixes(
                &path,
                &path,
                raw,
                &meta,
                &linters,
                &cfg,
                true,
                DEFAULT_MAX_FIX_PASSES,
            );
            prop_assert!(first.converged, "File hygiene fixes must converge");

            let second = converge_file_fixes(
                &path,
                &path,
                first.final_bytes.clone(),
                &meta,
                &linters,
                &cfg,
                true,
                DEFAULT_MAX_FIX_PASSES,
            );
            prop_assert!(second.converged);
            prop_assert_eq!(second.passes, 0);
            prop_assert_eq!(second.edits_applied, 0);
            prop_assert_eq!(second.final_bytes, first.final_bytes);
        }
    }
}

#[cfg(kani)]
mod kani_proofs {
    use lintpile_core::Span;

    use super::*;

    #[kani::proof]
    fn validated_text_edits_respect_multibyte_boundaries() {
        let span = Span {
            start: kani::any(),
            end: kani::any(),
        };
        let text = "aé";
        assert_eq!(
            valid_edit_range(span, text.len(), Some(text)),
            span.start <= span.end && span.end <= 3 && span.start != 2 && span.end != 2
        );
    }

    /// Mathematically proves for all bounded 2-edit combinations on a buffer of arbitrary length
    /// `0..=8` that `resolve_non_overlapping_edits` returns strictly sorted, in-bounds,
    /// non-overlapping edits and `apply_edits_to_bytes` never panics.
    #[kani::proof]
    fn prove_edit_resolution_and_splice_never_panic() {
        let len: usize = kani::any();
        kani::assume(len <= 8);
        let original = vec![b'a'; len];

        let s1: usize = kani::any();
        let e1: usize = kani::any();
        let s2: usize = kani::any();
        let e2: usize = kani::any();
        kani::assume(s1 <= 10 && e1 <= 10 && s2 <= 10 && e2 <= 10);

        let edits = vec![
            TextEdit {
                span: Span::new(s1, e1),
                replacement: "x".to_string(),
            },
            TextEdit {
                span: Span::new(s2, e2),
                replacement: "yz".to_string(),
            },
        ];

        let resolved = resolve_non_overlapping_edits(&edits, len);
        let mut prev_end = 0usize;
        for edit in &resolved {
            assert!(edit.span.start <= edit.span.end);
            assert!(edit.span.end <= len);
            assert!(edit.span.start >= prev_end);
            prev_end = edit.span.end;
        }

        let (_out, count) = apply_edits_to_bytes(&original, &edits);
        assert_eq!(count, resolved.len());
    }
}
