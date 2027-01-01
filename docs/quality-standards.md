# Quality and release checks

Run tasks from the checkout root with Python 3.11+ and Node.js 22+ (for the [site tests](development.md#publishing-the-rule-catalog)) available. Report results, skipped checks and platform limits. A passing task in [verify](../mise.toml) counts for the same revision, inputs and environment. Repeat affected checks when those change.

| When | What to run or review |
|---|---|
| While editing | `mise run quick` for type checking and formatting. Use [focused commands](development.md#check-the-rule-you-just-edited) for the change. |
| Before submitting any change | `mise run verify` includes workspace checks and tests, `test-rules`, `test-rule-quality`, `lint-rules`, Python checks, release signature integration, lint and self-check. CI also runs Rust doc tests. |
| Documentation | Check changed links and examples against their targets. No diagnostic fixture is needed for a wording correction. |
| Rules | Complete the [author review](rule-audit.md#review-a-proposed-rule). Pair a finding with a quiet lookalike. For workspace checks use [workspace tests](rule-authoring.md#native-packs), not inline fixtures alone. |
| Configuration schema | When changing `LintpileConfig` or schema generation, run `mise run schema`, review the diff and run `mise run schema-check` (the `checked_in_schema` regression also runs in workspace tests). For a sample setting alone, test the example against existing behavior. |
| Features and packaging | `mise run features` plus each affected standalone build in [distribution](vendoring-and-distribution.md) |
| Parsers and edits | Test counterexamples, arbitrary inputs, UTF-8 boundaries and repeat runs. Use property tests for general invariants and Kani where practical for a specific bounded claim. See [safe edits](#what-qualifies-as-safe) |
| Behavior and performance | A pinned [corpus comparison](benchmarking.md) with human review of new and resolved findings |
| Million-file scalability | Verify [discovery cost and diagnostic parity](large-workspaces.md#million-file-acceptance-tests) before claiming support. Record untested providers and incomplete coverage. |

Apply the [product requirements](requirements-review.md) to each claimed capability. Compare coverage, canonical findings and policy outcomes independently. Exclude volatile timing and machine-specific paths. Preserve diagnostic identity across cached, uncached, local and CI runs on equivalent inputs.

Use the [rule validation guide](rule-validation.md) for paired examples, adversarial testing and choosing a validation technique.

## Test the verifier with plausible wrong evidence

When a verification tool could accept the right result for the wrong input, try a planted failure. Start with a passing report. Substitute one detail while keeping the exit status and finding count unchanged. Check that the verifier rejects the substitution for the intended reason. A setup error does not count.

The [rule-quality tests](../scripts/test_rule_quality.py) replay a single-line loader call’s byte span for a multiline call and give both trigger variants the same findings in the wrong file. The two variants still agree. Derive the expected file and span from the fixture, not the reports being compared. For a quiet case, check coverage separately: an empty finding list cannot tell you which files the tool scanned.

## Choosing a binary reader

Start with the question the rule must answer and the bytes it can afford to read. For example, checking a texture's dimensions may require only a header. A decoder that loads every pixel exceeds that budget. For text such as JSON, XML or YAML, use a parser for that format.

1. Look for a maintained format-specific reader. Verify that it covers the relevant versions, works within the input and allocation limits, and can identify the failing field or offset.
2. If no reader fits, prefer `binrw` for custom byte-aligned layouts or partial headers. Use a specialist when bit packing, incremental input or another requirement makes the layout easier to express and validate.
3. Keep handwritten code focused on the remaining gap. Record the unsupported case or a representative measurement that justifies a custom parser.

| Tool | When to choose it | Example and trade-off |
|---|---|---|
| [Goblin](https://github.com/m4b/goblin) | The check needs format-specific ELF, PE or Mach-O metadata. | Inspect a packaged plugin's PE imports. Confirm the referenced tables fit the read budget. |
| [object](https://docs.rs/object/latest/object/) | The same check needs a common view of multiple object formats. | Inspect section names or symbols across platforms. Verify the common API exposes the distinctions the rule needs. |
| [binrw](https://docs.rs/binrw/0.15.2/binrw/) | Fields follow a known byte layout with endianness, offsets or version conditions. | Read an asset summary from a bounded slice. Its reader expects seeking, so a forward-only stream needs adaptation. |
| [Deku](https://docs.rs/deku/latest/deku/) | Fields frequently cross byte boundaries. | Describe packed replay records in bits. Test bit order independently of byte order. |
| [nom](https://docs.rs/nom/latest/nom/) | Parsing involves alternatives or chunks that may end mid-record. | Distinguish an incomplete record from malformed input. The caller must decide when to request more bytes or stop. |
| [Winnow](https://docs.rs/winnow/latest/winnow/) | A grammar benefits from composing parsers over a mutable input stream. | Parse a tagged sequence with contextual errors. Compare the same malformed fixture with nom before adopting either. |
| [Capstone](https://docs.rs/capstone/latest/capstone/) | The rule specifically depends on decoded CPU instructions. | Supply the architecture, mode and code bytes separately. A container reader alone is sufficient for metadata checks. |

These examples guide selection. They do not imply Lintpile ships every tool. Compare candidates on the same valid, truncated and oversized inputs. Check diagnostics, bytes read and allocations before claiming an advantage in speed or memory use.

## Parsing versioned files

The [Unreal reader](../crates/lintpile-unreal/src/uasset.rs) uses `binrw` for fixed-width imports while checking counts, offsets and string lengths itself. Validate lengths before allocating and preserve the field name in truncation errors.

Name each version threshold for the feature it introduces. Keep open-ended wire versions numeric and use enums for known layout choices. The [repository rule](../crates/lintpile-cli/rules/project/version-threshold.yaml) flags direct comparisons such as `file_version_ue5 >= 1016`. Use `file_version_ue5 >= UE5_PACKAGE_SAVED_HASH` so readers can see why the branch exists.

Keep boundary cases independent of the parser. Pair literal versions with expected layouts on both sides of each change. A writer can simplify fixture construction, but retain independently encoded bytes to catch errors shared by a reader and writer.

## What qualifies as safe

A safe rewrite preserves semantics, comments and literal data. For structural YAML fixes, `safety: safe` is an upper bound. If any edit overlaps a recognized comment node, the whole fix for that match requires `--unsafe-fixes`. Even a copied comment could move a directive. This guard relies on the language grammar and does not replace preservation tests. Assert the expected bytes and a fixed point. Exercise nested expressions, precedence, side effects, line endings and non-ASCII text. Offer a hint if the implementation cannot reliably generate a valid replacement.

For JavaScript, try renaming `pair([1,,2], [1,2])` and `pair([1,,2,3], [1,2,,3])`. Repeating `$$$S` in both arrays can copy the second list over the first. Even lengths and ordered values can agree while occupied keys change. Use separate captures for independent lists. Lintpile requires review if the rendered fragment changes hole positions by array in traversal order or cannot be parsed for this check. A trailing comma in `[1,2,]` is not a hole. This checks syntax slots, not runtime indices after spreading unknown values.

For Python and JavaScript call rewrites, test dialogue with continuation lines both inside and outside the call’s indentation. Rendering a replacement can insert spaces **inside** a string, even when the result parses and a second run changes nothing. For multiline replacements that differ from the template, Lintpile requires review when the rendered fragment cannot be parsed or its ordered multiline string tokens differ from the match. This can also flag intentional literal changes. Prefer matching the call and editing only the callee when the arguments must stay byte-identical.

The [executable Rust fixtures](../crates/lintpile-cli/tests/regression/behavior.rs) compile and run controlled programs before and after a CLI fix during workspace tests. One fixture requires an actual transformation and compares output including evaluation count. Another checks unchanged consumers of embedded bytes. Its unsafe control must break a fixed-size array and change a string comparison even when compilation succeeds. Add similar controls for each new class of behavior-sensitive rewrite. Keep external fixtures and corpus code inert. Ordinary checks, fixes and rule fixture tests never invoke this harness.

File-local checks cannot determine how other programs consume a path. All file hygiene edits require review, including BOM removal, line-ending normalization and final-newline insertion. The same policy applies to scoped fixes and source files.

The engine groups related edits, rejects malformed ranges and defers whole competing groups. An oscillation, exhausted budget or rejected syntax change returns an error before writing that file. The YAML pack checks previously parseable supported languages. A parser cannot prove semantic equivalence. File-only builds lack this parser check.

Writes use same-directory replacement and recheck content. A multi-file command can have already updated earlier files when a later file fails. Review changes in version control. Never stage or publish changes automatically.

The [interruption test](../crates/lintpile-engine/src/fix_files.rs) kills a child process during checkout, after it syncs the temporary file but before it replaces the source. At this point the original bytes remain and the complete proposed bytes can survive in a separate file beside the source. A killed process cannot run normal cleanup. Inspect any leftover before removing it; do not assume every temporary file belongs to Lintpile. Preview the intended path again before retrying. This test does not cover a kill during the rename, power loss or writes racing the final content check.

## Diagnostic policy

Use high confidence for directly demonstrated conditions. Prefer medium or low confidence for heuristic inference. Keep experimental rules advisory until reviewed on real examples. Check policy thresholds, category filters and shadow mode independently of the number of errors. Test the exit code, report and filesystem effects together.

Baseline version 3 records occurrence counts and scan provenance. Version 2 retains counts and version 1 loads as one occurrence per fingerprint. Only comparable full version 3 scans can authorize [reductions](ratcheting.md). Regenerate a reviewed baseline when duplicates or rule IDs change. Write it from an unfiltered scan.

## Supply chain review

Review provenance, licenses, build scripts and CI permissions when dependencies, build tools or workflows change. Include tools installed outside Cargo and transitive changes in the review.

1. Inspect the [lockfile](../Cargo.lock), manifests and [mise tasks](../mise.toml). Review changed origins, versions, checksums and enabled features against upstream releases. Confirm each addition serves a need. Run `mise exec -- cargo metadata --locked --offline --format-version 1` to inventory downloaded packages. Group external packages by target kinds `custom-build` and `proc-macro`. Review new [build scripts](https://doc.rust-lang.org/cargo/reference/build-scripts.html) and [procedural macros](https://doc.rust-lang.org/reference/procedural-macros.html) before building. Counts indicate review scope, not execution in every build.
2. Inspect [CI](../.github/workflows/ci.yml) and [Kani](../.github/workflows/kani.yml). Verify full action commit IDs against the intended upstream release, least required permissions and checkout credential handling. Review downloaded tool versions separately from action pins. Record moving toolchains such as Rust stable and the actual compiler used for a comparison.
3. Run `mise run lint` after review. The [dependency policy](../deny.toml) checks advisories and licenses and rejects [unknown registries and Git sources](https://embarkstudios.github.io/cargo-deny/checks/sources/cfg.html). Review duplicate versions and wildcard requirements separately. The lint task also checks unused dependencies and workflow conventions. Policy success leaves manual source review outstanding. Evaluate [cargo-vet](https://mozilla.github.io/cargo-vet/) if maintainers can curate review records and trusted imports.

## Filesystem coverage

The CI workspace tests run on Windows and Ubuntu. The Linux CLI regression creates two paths differing only by case, sets executable permissions and creates a dangling relative symlink. It checks full and selected scans with and without caching. Only the executable regular files should receive `files/no-unexpected-executable`, never a link or a non-executable asset. Run `mise exec -- cargo test --locked -p lintpile-cli --test regression linux_workspace_checks_real_modes_links_and_case_collisions` on Linux and confirm one test ran.

For local reproduction use a [WSL Linux filesystem](https://learn.microsoft.com/en-us/windows/wsl/filesystems) or a Linux container with a [native volume](https://docs.docker.com/engine/storage/volumes/). Check where both the checkout and temporary directory live. A Windows bind mount can retain host behavior. The regression uses the temporary directory, so choose a case-sensitive Linux location for `TMPDIR`. Test host-mounted paths separately with capability-specific expectations. Keep build outputs and caches separate per OS. Record filesystem type, symlink support, case behavior and mode preservation before comparing results.

## Optional depth

Keep mutation builds separate from ordinary Cargo artifacts. The `mutants` task uses `target/mutants`. For focused runs, set `CARGO_TARGET_DIR` to a dedicated absolute directory in the child process before invoking `cargo mutants`. A shared target can leave a mutated executable available to subsequent tests.

Run `mise run install-mutants` once if needed, then `mise run mutants`. Investigate surviving mutations before expanding the mutation set. Nextest covers executable tests. CI also runs Cargo doc tests. A proof harness establishes only its stated bounds and needs a successful Kani run.

The [Kani workflow](../.github/workflows/kani.yml) runs daily at 07:23 UTC and supports manual dispatch. Each proof-bearing library gets an independent 45-minute limit. Add new proof-bearing packages to the matrix. Regular pushes and pull requests keep the build, lint and test jobs. This follows the [Kani CI guidance](https://model-checking.github.io/kani/install-github-ci.html#faq) for expensive proofs.

### Investigating a slow proof

Use **Kani proofs → Run workflow** to select a single harness. The default `all` runs every proof in the three libraries, including new harnesses. Add new names to the manual menu if they need independent profiling. A name filter must match exactly one proof in the log. A single-harness result covers only that harness.

1. Compare the same revision and harness with CaDiCaL and Kissat. The workflow pins Kani 0.69.0 and uses [Kani's default solver, CaDiCaL](https://model-checking.github.io/kani/reference/attributes.html#kanisolversolver), for scheduled runs. Repeat measurements before changing the default.
2. Separate installation from verification using the job steps. The verification step reports wall time and peak resident memory for the whole invocation, including compilation. Single-harness runs enable verbose stage logs. Compare the last completed stage and the verifier's own timings before attributing a delay to SAT solving. A runner killed by the job timeout may lack final metrics.
3. If the delay occurs before solving, inspect the loops and allocations reached by symbolic data. The two-edit harness already limits buffers to eight bytes and endpoint values to ten. The package header proof covers arbitrary 64-byte inputs. Shrinking either domain changes the claim. Preserve [unwinding assertions](https://model-checking.github.io/kani/tutorial-loop-unwinding.html) and treat timeouts as inconclusive.

To reproduce a single run on a supported Linux installation, use `cargo kani --lib -p lintpile-engine --harness prove_edit_resolution_and_splice_never_panic --solver kissat --verbose`.

### UTF-8 line index regression

In [the timed-out CI job](https://github.com/guykisel/lintpile/actions/runs/51469154296/job/159053622581), Kani 0.69.0 with CBMC 6.11.0 reached more than 6,900 symbolic unwinding steps in the first harness. The input string has seven bytes. A concrete offset is clamped to its length and can move back at most three bytes to a UTF-8 boundary. The log shows symbolic expansion, not a runtime hang or a failed assertion.

The [line index harness](../crates/lintpile-core/src/diagnostic.rs) uses eight unwind steps for the seven-byte scan and final condition. It retains a symbolic `usize` and checks unwinding assertions. Verify with `cargo kani --lib -p lintpile-core --harness prove_line_index_never_panics_and_is_one_based --verbose` on Linux. If the bounded run stalls, reduce it to a standalone example and compare the last expanded loop with [Kani issue 5282](https://github.com/model-checking/kani/issues/5282) before filing a new report.

## Autofix techniques

Decide whether to edit independently of whether to report. These are design options, not promises of built-in fixes. Default to guidance when the required evidence is unavailable. A risky but well-defined edit may warrant explicit unsafe opt-in; a broken or ambiguous edit should not be offered at all.

| Technique | Example and implementation | Evidence before offering | Withhold or redirect when |
| --- | --- | --- | --- |
| Byte normalization | Insert final LF or remove BOM by exact range | Review byte diff and downstream data consumers. Existing file hygiene fixes are unsafe | Input is unsupported, byte identity matters or unsafe edits were not requested |
| Local token replacement | Correct a known spelling in a parsed field | Prove the intended field and replacement are unique; preserve quoting and trivia | Same spelling appears in user data or a different dialect |
| Expression rewrite | Replace a redundant wrapper with its argument | Reparse in context; compare types, precedence, evaluation count and exceptions | Conversion, ownership, overload resolution or side effects could change |
| Statement deletion | Remove temporary debugging output | Verify the enclosing block stays valid, arguments have no effects and comments survive | Single-statement branch, useful logging or side-effecting argument. Prefer a hint |
| Paired edits | Change delimiters or update two associated tokens | Emit one group against the original bytes; test an overlap with just one member | Partial application would break the pair; defer a competing group intact |
| Sorting and deduplication | Canonicalize an explicitly unordered set | Demonstrate permutation and duplicate invariance in the consumer; keep comments attached | Import effects, INI array operators or last-wins precedence matter |
| Cross-file migration | Rename a task and its XML users or move an asset with its sidecar | Prefer an owning refactor or editor tool with project-wide validation and recovery | Snapshot incomplete or atomic multi-file replacement required. Lintpile writes are per file |

**Verify the refusal path too.** Check original bytes, diagnostic and span; preview with `fix --diff`; compare exact post-edit bytes and consumer behavior; run again for a fixed point. Separately test a quiet control, a reported case with no edit, conflicting groups and an invalid proposal. Distinguish an unsafe edit skipped by policy from a refused plan. Neither should change the affected bytes in isolation. See [fixture companions](rule-authoring.md#structural-example) and [behavior controls](research/autofix-validation.md).

**Rechecked control:** on Windows at `2b78ba8a74914bdc764b19298fb889f075ef43d4` with the debug CLI, start in a temporary workspace with VCS disabled and `token.txt` containing exactly `abc`. `check --no-cache --format agent` reported a final newline insertion at column 4. Default `fix` and `fix --diff --unsafe-fixes` preserved three bytes. `fix --unsafe-fixes` emitted `abc` plus LF and a repeat made no edit. All exited 0. This checks policy and convergence, not preservation of the unchanged consumer's behavior.
