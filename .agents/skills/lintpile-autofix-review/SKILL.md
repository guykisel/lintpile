---
name: lintpile-autofix-review
description: Use for lintpile fix safety, overlapping edits, convergence and file write regression reviews.
---

Identify the [edit technique and refusal case](../../../docs/quality-standards.md#autofix-techniques) before proposing a rewrite.

1. Read docs/quality-standards.md and inspect the rule and engine edit paths. Use an authorized disposable fixture for writes. Record initial bytes and verify `check --no-cache --no-telemetry` leaves them intact. Test configured writers separately when relevant.
2. Assert diagnostic span, exit code, exact golden bytes and reparse success. Apply twice and require byte stability. Test precedence, multiline strings, Unicode offsets, CRLF, conflicting edits and refusal with untouched bytes.
3. Require evidence of preserved behavior for Safe. Classify uncertain rewrites as Unsafe or refuse. Add property tests and bounded Kani harnesses where appropriate. For review alone, target the uncertain behavior and report untested cases. Run `mise run verify` before submitting changes.

Pair each proposed edit with a case where the fix must be withheld. Challenge shadowed names, evaluation count, side effects, short-circuiting and overlapping edits. Compare the same behavior before and after using controlled local fixtures. Keep third-party corpus code inert. Check already-correct input and verify a failed write preserves the affected file. Report the scope of any multi-file partial success.
