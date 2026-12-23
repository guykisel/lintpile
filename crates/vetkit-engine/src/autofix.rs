use std::collections::{BTreeMap, HashSet};

use camino::Utf8Path;
use tracing::{debug, info_span, warn};
use vetkit_core::{
    Baseline, FileContext, FileMetadata, FixSafety, Linter, SuppressionIndex, TextEdit,
    VetkitConfig,
};

/// Default upper bound on fix passes per file to guarantee termination (Ruff pattern).
pub const DEFAULT_MAX_FIX_PASSES: usize = 10;

/// Result of running the bounded multi-pass autofix convergence loop on a single file.
#[derive(Debug, Clone)]
pub struct FileConvergenceResult {
    pub final_bytes: Vec<u8>,
    pub changed: bool,
    pub edits_applied: usize,
    pub passes: usize,
    pub converged: bool,
    pub oscillated: bool,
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
    config: &VetkitConfig,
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
    config: &VetkitConfig,
    allow_unsafe: bool,
    max_passes: usize,
    baseline: Option<&Baseline>,
) -> FileConvergenceResult {
    let _span = info_span!("vetkit::autofix_converge", path = %rel_path).entered();
    let cap = max_passes.max(1);
    let mut current = initial_bytes;
    let mut seen_hashes = HashSet::new();
    seen_hashes.insert(blake3::hash(&current));

    let mut total_edits = 0usize;
    let mut passes = 0usize;
    let mut changed = false;

    for pass in 1..=cap {
        let mut meta = metadata.clone();
        meta.size = current.len() as u64;
        let ctx = FileContext::from_bytes_with_meta(
            abs_path.to_path_buf(),
            rel_path.to_path_buf(),
            current.clone(),
            meta,
        );
        let Some(pass_edits) = collect_pass_edits(&ctx, linters, config, allow_unsafe, baseline)
        else {
            break;
        };

        if pass_edits.is_empty() {
            return FileConvergenceResult {
                final_bytes: current,
                changed,
                edits_applied: total_edits,
                passes,
                converged: true,
                oscillated: false,
            };
        }

        let (next, applied) = apply_edits_to_bytes(&current, &pass_edits);
        if applied == 0 || next == current {
            return FileConvergenceResult {
                final_bytes: current,
                changed,
                edits_applied: total_edits,
                passes,
                converged: true,
                oscillated: false,
            };
        }

        if ctx.text().is_some()
            && !std::str::from_utf8(&next).is_ok_and(|after| {
                linters
                    .iter()
                    .all(|l| l.accepts_rewrite(&ctx, after, config))
            })
        {
            warn!(path = %rel_path, "rejecting rewrite that introduces a syntax error");
            break;
        }
        passes = pass;
        total_edits += applied;
        changed = true;

        let next_hash = blake3::hash(&next);
        if !seen_hashes.insert(next_hash) {
            warn!(
                path = %rel_path,
                pass,
                "autofix oscillation detected; halting convergence loop"
            );
            return FileConvergenceResult {
                final_bytes: current,
                changed,
                edits_applied: total_edits,
                passes,
                converged: false,
                oscillated: true,
            };
        }

        debug!(path = %rel_path, pass, applied, "autofix pass applied edits");
        current = next;
    }

    warn!(
        path = %rel_path,
        max_passes = cap,
        "autofix failed validation or exhausted its pass budget"
    );
    FileConvergenceResult {
        final_bytes: current,
        changed,
        edits_applied: total_edits,
        passes,
        converged: false,
        oscillated: false,
    }
}

fn collect_pass_edits(
    ctx: &FileContext,
    linters: &[Box<dyn Linter>],
    config: &VetkitConfig,
    allow_unsafe: bool,
    baseline: Option<&Baseline>,
) -> Option<Vec<TextEdit>> {
    let suppressions = ctx.text().map(SuppressionIndex::parse);
    let raw = linters
        .iter()
        .flat_map(|l| l.check_file(ctx, config))
        .collect();
    let (mut kept, _) = super::filter_diagnostics(raw, config, suppressions.as_ref());
    if let Some(base) = baseline {
        base.filter(&mut kept);
    }
    let groups = kept
        .into_iter()
        .filter_map(|d| d.fix)
        .filter(|fix| allow_unsafe || fix.safety == FixSafety::Safe)
        .map(|fix| fix.edits);
    select_groups(ctx, groups)
}

fn valid_edit_range(span: vetkit_core::Span, len: usize, text: Option<&str>) -> bool {
    span.start <= span.end
        && span.end <= len
        && text.is_none_or(|s| s.get(span.start..span.end).is_some())
}

/// Reject malformed groups. Defer a whole competing fix to the next pass.
fn select_groups(
    ctx: &FileContext,
    groups: impl IntoIterator<Item = Vec<TextEdit>>,
) -> Option<Vec<TextEdit>> {
    let mut selected = BTreeMap::<usize, TextEdit>::new();
    for mut group in groups {
        group.sort_by_key(|e| e.span.start);
        if group
            .iter()
            .any(|e| !valid_edit_range(e.span, ctx.bytes.len(), ctx.text()))
            || group.windows(2).any(|pair| {
                pair[0].span.end > pair[1].span.start || pair[0].span.start == pair[1].span.start
            })
        {
            return None;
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
            continue;
        }
        selected.extend(group.into_iter().map(|edit| (edit.span.start, edit)));
    }
    Some(selected.into_values().collect())
}

#[cfg(test)]
mod proptests {
    use camino::Utf8PathBuf;
    use proptest::prelude::*;
    use vetkit_core::Span;
    use vetkit_files::FilesLinter;

    use super::*;

    fn arb_edit(max_len: usize) -> impl Strategy<Value = TextEdit> {
        (0..=max_len + 4, 0..=max_len + 4, "[a-z\n ]{0,4}").prop_map(|(a, b, repl)| TextEdit {
            span: Span::new(a.min(b), a.max(b)),
            replacement: repl,
        })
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
        fn files_linter_never_panics_and_safe_fix_is_idempotent(
            raw in prop::collection::vec(any::<u8>(), 0..256),
        ) {
            let linters: Vec<Box<dyn Linter>> = vec![Box::new(FilesLinter::new())];
            let cfg = VetkitConfig::default();
            let path = Utf8PathBuf::from("src/fuzz.txt");

            // 1. Check invariant: every emitted span is strictly within bounds.
            let ctx = FileContext::from_bytes(path.clone(), path.clone(), raw.clone());
            for diag in linters[0].check_file(&ctx, &cfg) {
                if let Some(span) = diag.location.span {
                    prop_assert!(span.start <= span.end);
                    prop_assert!(span.end <= raw.len());
                }
                if let Some(fix) = diag.fix {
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
                false,
                DEFAULT_MAX_FIX_PASSES,
            );
            prop_assert!(first.converged, "FilesLinter safe fixes must converge");

            let second = converge_file_fixes(
                &path,
                &path,
                first.final_bytes.clone(),
                &meta,
                &linters,
                &cfg,
                false,
                DEFAULT_MAX_FIX_PASSES,
            );
            prop_assert!(second.converged);
            prop_assert_eq!(second.edits_applied, 0);
            prop_assert_eq!(second.final_bytes, first.final_bytes);
        }
    }
}

#[cfg(kani)]
mod kani_proofs {
    use vetkit_core::Span;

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
