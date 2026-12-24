---
name: vetkit-autofix-review
description: Use for vetkit fix safety, overlapping edits, convergence and file write regression reviews.
---

1. Read docs/quality-standards.md and inspect the rule and engine edit paths. Reproduce in a temporary project. Record initial bytes and verify check leaves them intact.
2. Assert diagnostic span, exit code, exact golden bytes and reparse success. Apply twice and require byte stability. Test precedence, multiline strings, Unicode offsets, CRLF, conflicting edits and refusal with untouched bytes.
3. Require evidence of preserved behavior for Safe. Classify uncertain rewrites as Unsafe or refuse. Add property tests and bounded Kani harnesses where appropriate. Run mise run verify and report any untested cases.
