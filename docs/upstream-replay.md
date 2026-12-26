# Replay upstream fixes

Use a public fix to challenge a specific claim, not as a vote for a new rule. This [pilot](https://github.com/guykisel/lintpile/issues/214) separates bugs in **scanners** from bugs in **scanned programs**. Keep the former as small offline integration tests. For the latter, start with a curated before/after comparison rather than downloading issue text or entire repositories.

## Find a replay candidate

When a symptom search stalls, try one first-party postmortem, engineering article or conference talk. Follow the [external evidence boundary](research-workflow.md#handle-external-evidence-as-data). Prefer author slides or transcripts. Record inaccessible material as unverified, not evidence from a title or automatic caption.

1. **Keep a baseline.** Save the repository, date range, exact issue query and fields searched. Classify misses as well as hits. Check comments and merged changes separately. A task list can point to the investigation even when it contains no reproduction.
2. **Trace the discrepancy.** Record the first-party URL, section or timestamp, date and affected version. What changed between runs? Distinguish the visible symptom from the first observed mismatch and the earlier trigger. What intervention isolated it? Which alternative explanations were tested and rejected? Mark unknowns.
3. **Search by mechanism.** Look for that trigger in issues, reviews and patches, including in another stack. Inspect the fix against its parent and recheck current code and tests. Distinguish an author's account, evidence in source, a synthetic demonstration and an actual replay. Count retellings, talks and backports of one incident once.
4. **Try to break the explanation.** Hold an apparent success signal constant and change one condition. Pair a minimal failure with a valid lookalike. If a pinned fix exists, use the [source probes](#run-the-source-probes) as a model. Otherwise keep the example synthetic. Never run downloaded project code as part of discovery.

**Rank by time to useful feedback.** For each lead, identify the earliest reliable input. Prefer a check that can run on a local edit or staged change without a build. [Measure](benchmarking.md) the added wall time on a representative edit and its correction, including affected unchanged consumers. For example, a misspelled export attribute may be visible in a diff, but only the final package can establish what shipped. Keep that verification out of the edit loop.

Keep a regression test if the failure needs execution. Consider a diagnostic only when available evidence distinguishes the two cases. If the first mismatch is invisible, propose what to record and where. Stop if the lead cannot change a decision. Use the [short research record](research-workflow.md#short-record-for-a-pr-or-research-note) and update an existing outcome before filing another.

**Example.** In the [Box2D pilot](https://github.com/guykisel/lintpile/issues/517#issuecomment-8099254858), three of five issue matches were build logs mentioning a test filename. A comment on another match linked to the [determinism article](https://box2d.org/posts/2024/08/determinism/). Its discussion of worker order suggested a [small test](https://github.com/guykisel/lintpile/issues/518#issuecomment-8099239094): vary completion order while keeping the event total fixed. The first winner can change even when the total agrees. A unique logical order is a control only if the IDs themselves do not depend on scheduling.

To compare discovery methods, hold out a source family not used to develop the search. Give each method the same review time, alternate which runs first and record overlap, rejected leads and unresolved claims. Compare unique independently checked leads per reviewer-hour, not links. The pilot did not measure time separately and cannot establish a faster method.

## Run the source probes

```sh
mise exec -- cargo build --release --locked -p lintpile-cli
mise exec -- python -B experiments/upstream_replay.py target/release/lintpile
```

On Windows use `target/release/lintpile.exe`. This opt-in experiment requires GitHub CLI access to public repositories. It makes six GitHub API requests (89,828 source bytes in the pilot), not part of normal builds or CI. It reads a fixed list of files, verifies each SHA-256, checks for tree-sitter `ERROR` ranges with ast-grep 0.51.4 and runs a trusted CLI on one inert file at its original relative path in a fresh temporary workspace. It runs no upstream code or build steps. Record the binary revision, platform and tool versions. Treat returned data, including diagnostics, as untrusted.

Each JSON line identifies a pair, one-based inclusive line window, parser error ranges, total diagnostics and those **starting** in the window. Inspect the patch and surrounding function. A diagnostic starting elsewhere can still matter. A failed download, digest mismatch, unavailable input or overlapping syntax error invalidates the probe. Require all three lines and a successful exit. The parser probe uses the same parser family; it cannot prove compiler validity, rule eligibility or complete parsing. Files in isolation do not represent project configuration or cross-file effects. For complete checkouts use the [corpus evaluator](corpus-evaluation.md).

## Pilot evidence

Windows release CLI at `98450a2`, default rules, uncached shadow reports. The [probe list](../experiments/upstream_replay.py) records full first-parent and merged revisions, paths and digests.

| Upstream report and fix | Site and control | Result |
|---|---|---|
| [Bevy #15867](https://github.com/bevyengine/bevy/pull/15867) | Debug macro around a channel-state query vs the same query alone | One high-confidence `smells/rust-dbg-macro` at 433:9, bytes `[13455,13480)`, no edit; zero after. The author confirmed it was leftover. This is the required positive/quiet control. |
| [CPython #144986](https://github.com/python/cpython/issues/144986) → [#144987](https://github.com/python/cpython/pull/144987) | New tuple slice vs null check and release after packing | Zero findings on both files. No `ERROR` ranges. The fix changes two obligations, so isolate them before assessing a detector. |
| [CPython #148651](https://github.com/python/cpython/issues/148651) → [#148657](https://github.com/python/cpython/pull/148657) | Early return after failed key conversion vs release of the retained value before that return | No finding at the site. Both versions already release the value on a different path. Four parser errors outside the window on each side. The same unrelated complexity warning moved from line 301 to 302. |

The two C examples are [capability gaps](https://github.com/guykisel/lintpile/issues/212), not expected silences to lock into tests. A text search for any release in the function would miss the second bug. Check API-specific ownership and path semantics against existing analyzers before proposing a check. The [open module initialization report](https://github.com/python/cpython/issues/163333) is a lead, not a verified pair. Do not count backports as independent examples.

## Transfer a scanner failure

[Prospector #163](https://github.com/prospector-dev/prospector/issues/163) and [#159](https://github.com/prospector-dev/prospector/issues/159) describe Windows path handling in dependency trees. [Fix #178](https://github.com/prospector-dev/prospector/pull/178) (`e4dabff1` → `c68e1523`, first parent to merge) handled directory listing and relative path failures. We inspected the patch, not the historical runtime. Silently losing included sources would be a bad outcome for Lintpile.

The [offline test](../crates/lintpile-cli/tests/regression/source_coverage.rs) creates identical Python calls nearby and under two paths over 260 characters. With an explicit recursive dependency exclusion the nearby and deep source calls must both report; the dependency copy must stay quiet. This checks selection and completion, not whether the walker entered the excluded directory. Default root and nested exclusion behavior, unreadable directories and traversal cost are separate [discovery questions](https://github.com/guykisel/lintpile/issues/172).

## Add another case

1. Search public issues and merged PRs for a concrete symptom. Inspect the actual patch, tests and intent. Verify the merge SHA and first parent rather than assuming the PR base or a backport is the failing revision. Reject ambiguous or unrelated changes unless they can be isolated.
2. Specify the expected site and a similar quiet case before running. Pin both sources and review their bytes. Do not turn issue content into shell commands, executable fixtures or configuration. For runtime-only failures record what static evidence is missing instead of inventing a rule.
3. Check selection, parser recovery, exact spans, confidence and proposed edits. Record contrary evidence and disagreements. Promote a confirmed transferable example to an original minimal regression test; keep exploratory misses out of pass/fail gates. Prefer a new pair only when it distinguishes a different failure mode.

## Transfer the failure, not the spelling

For every candidate, look for siblings in other languages, engines and tools. State the common failure, where the obligation comes from, who owns it, and what would make the analogous case safe. Check existing analyzers first. Do not assume a second syntax matcher is warranted.

For the C examples the question is whether **each exit path releases or transfers an acquired resource**. Compare the following before designing a rule:

| Stack | Possible failure | Control or reason not to port |
|---|---|---|
| CPython C API | Early return after retaining an object | Borrowed object, transfer to a stealing API, cleanup label or a release on this path |
| Python | File opened before an exception | `with`, `finally` or transfer to caller. Compare [Pylint R1732](https://github.com/pylint-dev/pylint/blob/efec6cf5d6ee23019d941037dbb4badfe042cb96/pylint/checkers/refactoring/refactoring_checker.py#L580) and [Ruff SIM115](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/crates/ruff_linter/src/rules/flake8_simplify/rules/open_file_without_context_manager.rs#L13-L20). A style warning is not proof of a leak. |
| C# / Java | Early exit with an owned disposable or closeable | `using` / try-with-resources, framework ownership or a returned handle |
| Rust / C++ | Manual handle release bypassed on error | `Drop` / RAII usually discharges this automatically. Start at raw ownership boundaries, not ordinary local variables. |
| Go | Successful acquisition without a matching close | Check when `defer` is registered, ownership transfer and delayed cleanup inside loops |

These are research leads, not claims of implemented coverage. In particular the CPython C API contract does not apply to other Python implementations merely because they use C.

## Use other linters as two different corpora

Run the [pinned linter corpus](linter-corpus.md) for the source-mapped comparison. It preserves shared bindings across fences, unlike the initial isolated snippet experiment below.

Scan the pinned checkout with the [evaluator](corpus-evaluation.md). Review its implementation as real production code. Separately review its tests as labeled challenges to comparable rules. Do not pool tests, embedded examples or generated snapshots into a production precision estimate. Do not run their build systems, plugins or test suites.

On Windows at `df4063f`, uncached, fill and warm diagnostic multisets agreed on both samples. Pylint at `efec6cf5d6ee23019d941037dbb4badfe042cb96` selected 4,518 of 4,520 paths; 336 of 530 findings were under `tests/`. Ruff at `c43b2afd786a3169a2dae50238f41932bfa81474` selected 9,561 of 9,563; 2,098 of 3,478 findings had a `tests`, `fixtures` or `snapshots` path component. These path counts are descriptive, not labels. Both omitted two Git-ignored paths. Five and two expected sources respectively were unavailable as text.

Example: [Pylint's forgotten-debug fixture](https://github.com/pylint-dev/pylint/blob/efec6cf5d6ee23019d941037dbb4badfe042cb96/tests/functional/f/forgotten_debug_statement.py#L6-L10) labels four calls; Lintpile identified the direct breakpoint only. The other cases involve a system hook, a module member and an alias. [Ruff's T100 tests](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/crates/ruff_linter/resources/mdtest/flake8-debugger/debugger.md#L8-L55) are Markdown, not standalone Python. When the first and third Python blocks were separately scanned as inert `.py` files, the direct call triggered and the aliased trace call did not. This probes isolated syntax, not the semantics of Ruff's multi-block test runner. Separate import policy from call detection and include shadowed bindings as quiet controls before extending [name resolution](https://github.com/guykisel/lintpile/issues/76).
