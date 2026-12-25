# Can a safe fix break a working program?

2026-12-23 · [Research workflow](../research-workflow.md) · [Validation tests](../../crates/lintpile-cli/tests/regression/behavior.rs)

The [preview implementation](https://github.com/guykisel/lintpile/pull/11) checked edit ranges, syntax for supported languages and convergence. Could those checks justify automatically adding a final newline? A single unchanged consumer whose build or behavior changed would disprove that claim.

## Evidence from other projects

The upstream evidence below comes from source inspection. We did not run their suites or add their dependencies.

| Technique | What it can establish | Remaining gap |
| --- | --- | --- |
| [ESLint fixture expectations](https://github.com/eslint/eslint/blob/e2772811a8595d161870835ff04822b25a2cdf45/lib/rule-tester/rule-tester.js#L1498) | Distinguish a required edit from an expected absence of fixes | Expected text can still encode a mistake |
| [Ruff convergence tests](https://github.com/astral-sh/ruff/blob/beea8cdfec826802a7d9ecada3b38156eb693e77/crates/ruff_linter/src/test.rs#L254-L325) | Catch unstable edits and new parse errors | A stable result can change behavior |
| [Black equivalence checks](https://github.com/psf/black/blob/8a737e727ac5ab2f1d4cf5876720ed276dc8dc4b/src/black/__init__.py#L1046-L1060) | Compare syntax trees where formatting should preserve structure | An unchanged source tree can read different data |
| [Cargo verification](https://github.com/rust-lang/cargo/blob/840b83a10fb0e039a83f4d70ad032892c287570a/src/cargo/ops/fix/mod.rs#L729-L742) | Recheck a build and restore edits on failure under the normal policy | A changed program can still compile |
| [Babel executable fixtures](https://github.com/babel/babel/blob/61647ae2397c82c3c71f077b5ab109106a5cac0f/packages/babel-helper-transform-fixture-test-runner/src/index.ts#L325-L339) | Check observable properties of transformed programs | Coverage depends on the chosen examples and assertions |

## Two local controls

On Windows with Rust 1.100.1, start with the tree of [7cda441](https://github.com/guykisel/lintpile/commit/7cda441). In a temporary project with default workspace settings, put exactly three bytes (`abc`) in `token.txt`. Build the consumer before and after `lintpile fix token.txt`. The pre-fix expectation in each case is a successful build and unchanged behavior.

| Consumer | Before | After the original default fix |
| --- | --- | --- |
| `pub const TOKEN: &[u8; 3] = include_bytes!("token.txt");` | Library compiled | Compiler error E0308, four bytes instead of three |
| `fn main() { println!("{}", include_str!("token.txt") == "abc"); }` | Compiled and printed `true` | Compiled and printed `false` |

Both checks reported a safe insertion at byte offset 3. Preview preserved the bytes. Applying the fix added LF and the second application made no changes. The compiler exposed only the first failure.

[PR #19](https://github.com/guykisel/lintpile/pull/19) moved file hygiene edits behind explicit opt-in and separated transformation fixtures from preservation fixtures. The cost is an extra review step even for ordinary source files. Reconsider a narrower default only with evidence that it protects exact-byte consumers in scoped and whole-project runs.

Run `mise run test` for the controlled Rust regressions, including the unsafe controls and a genuine test-only rewrite. Run `mise run test-rules` for fixture expectations. Compiling trusted programs costs test time and requires Rust. Ordinary linting does not execute user projects. These tests establish behavior for the examples, not every possible consumer.

## Follow-up questions

These are proposed experiments. Start with the existing [testing strategy](../rule-testing-strategy.md) and extend the [regression tests](../../crates/lintpile-cli/tests/regression/behavior.rs) where they leave a gap.

- **Translation validation.** Can an independent check reject a precedence-changing edit even when parsing succeeds? Compare a grouped rewrite with a missing-parentheses variant. Accept the former, reject the latter and report unsupported constructs as unknown.
- **Differential testing.** Extend the [Rust controls](../../crates/lintpile-cli/tests/regression/behavior.rs) to one controlled Python example. Compare output, exception type and side effects. Catch a compiling rewrite that changes an exception while accepting an equivalent rewrite.
- **Metamorphic testing.** Vary whitespace, redundant grouping and unrelated local names in a known positive and a refusal. Recompute spans. Require the same fix eligibility, observable result and stable second pass for every equivalent variant.
- **Compiler fuzzing.** Generate bounded, well-typed expressions with a fixed seed. Include short-circuiting and counted side effects. Seed a double evaluation and require a reproducible, minimized counterexample. Report skipped or invalid inputs separately.
- **Mutation testing.** Mutate a replacement, remove a safety guard and duplicate an evaluation in disposable copies. Each non-equivalent mutant must fail the intended assertion. Count setup failures separately and inspect survivors.
- **Automated program repair.** Construct two candidate edits that pass the same visible example. Hold back empty input and shadowed-name cases. Check whether independent tests reject the overfit edit while accepting the valid one.
- **Structural equivalence.** Compare parse-only checks with normalized syntax trees on harmless spacing and a regrouped expression. Require detection of the changed grouping. Keep the embedded-data case as a control showing what syntax trees cannot detect.
- **Project validation.** In a disposable, trusted project compare a clean build, a pre-existing failure and a failure introduced by an edit. Distinguish all three and preserve unrelated changes. Ordinary checks must never run project commands.

Start with the mutation controls to check that the current assertions can detect an incorrect edit. Defer broader generation until a known fault can be detected reliably. Reopen upstream tool adoption only if a measured gap justifies the installation and maintenance costs.
