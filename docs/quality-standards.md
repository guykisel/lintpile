# Quality and release checks

Run from the project root. Record command status and identify skipped checks explicitly.

Apply the [product requirements](requirements-review.md) to each claimed capability. Compare coverage, canonical findings and policy outcomes independently. Exclude volatile timing and machine-specific paths. Preserve diagnostic identity across cached, uncached, local and CI runs on equivalent inputs.

| Scope | Required evidence |
|---|---|
| Code and rules | `mise run check`, `mise run test`, `mise run test-rules`, `mise run lint` and `mise run vet` |
| Rule behavior and cost | `mise run lint-rules`, `mise run test-rule-quality` with Python 3.10+ and the [author review checklist](rule-audit.md#review-a-proposed-rule) |
| Configuration | Regenerate with `mise run schema` and review the diff. `mise run schema-check` compares bytes without writing. |
| Features and packaging | `mise run features` plus each affected standalone build in [distribution](vendoring-and-distribution.md) |
| Parsers and edits | Counterexamples, arbitrary inputs, UTF-8 boundary checks, a repeated run and bounded Kani proofs where practical |
| Behavior and performance | A pinned [corpus comparison](benchmarking.md) with human review of new and resolved findings |
| Million-file scalability | Verify [discovery cost and diagnostic parity](large-workspaces.md#million-file-acceptance-tests) before claiming support. Record untested providers and incomplete coverage. |

## What qualifies as safe

A safe rewrite preserves semantics, comments and literal data. Assert the expected bytes and a fixed point. Exercise nested expressions, precedence, side effects, line endings and non-ASCII text. Offer a hint if the implementation cannot reliably generate a valid replacement.

The engine groups related edits, rejects malformed ranges and defers whole competing groups. An oscillation, exhausted budget or rejected syntax change returns an error before writing that file. The YAML pack checks previously parseable supported languages. A parser cannot prove semantic equivalence. File-only builds lack this parser check.

Writes use same-directory replacement and recheck content. A multi-file command can have already updated earlier files when a later file fails. Review changes in version control. Never stage or publish changes automatically.

## Diagnostic policy

Use high confidence for directly demonstrated conditions. Prefer medium or low confidence for heuristic inference. Keep experimental rules advisory until reviewed on real examples. Check policy thresholds, category filters and shadow mode independently of the number of errors. Test the exit code, report and filesystem effects together.

Baseline version 2 records occurrence counts. Version 1 loads as one occurrence per fingerprint. Regenerate a reviewed baseline when duplicates or rule IDs change. Write it from an unfiltered scan.

## Optional depth

Run `mise run install-mutants` once if needed, then `mise run mutants`. Investigate surviving mutations before expanding the mutation set. Nextest covers executable tests. CI also runs Cargo doc tests. A proof harness establishes only its stated bounds and needs a successful Kani run.
