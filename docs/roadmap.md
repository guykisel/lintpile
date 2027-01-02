# Lintpile roadmap

The [December audit](project-audit-2026-12-23.md) records the original failures. The [README](../README.md) describes current behavior. Use the milestones below to decide when to change defaults.

The [product requirements and acceptance cases](requirements-review.md) connect these milestones across engines, VCS providers and CI. Resolve the coverage and snapshot questions before relying on new blocking checks.

The [static analysis experiments](research/static-analysis.md) start with BuildGraph conditions and a C++ literal comparison. Use their controls to decide whether a shared representation would help with change review or calls through helpers. Keep convention mining exploratory until reviewers assess held-out examples.

## Which change to pick next

**Choose the outcome before comparing priorities.** If asked to build shared capabilities for new rules, start with [analysis operations](https://github.com/guykisel/lintpile/issues?q=is%3Aissue%20is%3Aopen%20label%3A%22analysis%20capability%22). Rank available work within that set. If a change is taken, choose an independent operation. If none can proceed, explain the blocker rather than switching to a rule audit.

| What does the next author need? | What to deliver |
|---|---|
| A fact the rule can't get yet | [Build a reusable analysis](#build-a-reusable-analysis). Start with reference resolution or lexical binding. |
| Less work to declare and run the rule | [Improve native authoring](#make-the-next-rule-easier-to-write) under [the platform goal](https://github.com/guykisel/lintpile/issues/1049). |
| Evidence that the rule actually works | [Improve verification](#make-the-next-rule-easier-to-verify), such as comparing results across scopes. |

For discretionary work, compare the leading candidate with the strongest alternative within scope and priority. Recheck the issue's premise against the [current toolchain](principles.md#prioritize-gaps-in-coverage) and the last portfolio decision. Which failure would someone catch sooner, or which step could the next author skip? Weigh that gain against ongoing upkeep and the work displaced. Configuring a tool, integrating its evidence or retiring duplicate work can beat adding a rule.

Keep one lead through adoption and verification. Follow explicit research requests on their own terms. Don't make urgent fixes wait for platform work.

For example, a report that [overwrites a baseline](https://github.com/guykisel/lintpile/pull/1124) warrants a fix even if few people choose that path. Another spelling of a grouped script call might instead belong in the [shared call tests](architecture.md#compose-and-test-a-local-fact). Does it expose a new failure in both identifier and state checks? Test both callers before deciding whether to change the shared parser, one rule or neither. A fixture establishes behavior, not frequency.

Preserve the [checkout refusal tests](https://github.com/guykisel/lintpile/pull/781) and [interruption test](quality-standards.md#what-qualifies-as-safe) when changing writes.
Preserve the [explicit path fix](https://github.com/guykisel/lintpile/pull/776) when changing input selection. Check for [ambiguous module identities](https://github.com/guykisel/lintpile/issues/498) before trusting a clean graph. [SARIF now withholds unsafe replacements](https://github.com/guykisel/lintpile/pull/736); retain the finding when a fix is withheld.

## Review the portfolio

Revisit the affected checks when a batch of changes adds a second consumer, a competing tool changes coverage or a corpus comparison challenges a default. Review the combined result before extending it again.

- **Value:** [Compare deployed rules](rule-portfolio.md#review-a-deployed-rule) on the same cases. Which corrections were unique or earlier? Which reports only added review time?
- **Architecture:** Trace one shared fact from input to both consumers. What repeated work disappeared? For example, [Unreal import budgets and cycles](incremental-analysis.md#reuse-unreal-header-imports-between-checks) can reuse decoded imports but must reconsider the current mounts. If a new layer saves neither work nor mistakes, try removing it.
- **Workflow:** Can a person or agent verify the correction with fewer steps and the same evidence? Check a missing input as well as a repair. A shorter investigation that misses an unchanged caller is a regression.

Record the decision, evidence and what would reverse it on the existing issue or PR. Update the affected scope or priority when the remaining value changes. If another tool now suffices, document the replacement and [migration](rule-portfolio.md#review-a-deployed-rule) before retiring a check. No separate scorecard is needed.

## Build a reusable analysis

Name the question and two uses. Implement the smallest operation that returns evidence a caller can inspect **without running another rule**. Show the first caller and what the second no longer has to implement. Test a positive case, a near miss and unavailable evidence. Record the working example and its limits in the [capability inventory](architecture.md#capability-inventory).

For instance, [reference resolution](https://github.com/guykisel/lintpile/issues/129) asks which active provider defines a key. A script GUID and an XML task name need different parsing, but both can use [the same lookup](architecture.md#resolve-a-reference). A benchmark comparing their answers doesn't supply the lookup.

An independent next operation is [lexical binding](https://github.com/guykisel/lintpile/issues/76). A debugger check and a game API check both need the declaration behind a Python name. Have the lookup return a declaration site or uncertainty. Leave the meaning of that call to the rule.

## Make the next rule easier to write

The [current `Linter` trait](../crates/lintpile-core/src/rule.rs) describes a pack. The [files pack](https://github.com/guykisel/lintpile/pull/1130) now binds checks to declarations. [Try a second pack](https://github.com/guykisel/lintpile/issues/1059) against its existing direct code. Keep project YAML rules simple.

1. **Declare once.** Start with [file size and encoding](../crates/lintpile-files/src/lib.rs). Use one declaration for the catalog entry and diagnostic defaults. Preserve [the BOM distinction](../crates/lintpile-cli/tests/regression/registration.rs): the same rule can warn and offer an unsafe edit for UTF-8 but report an error without an edit for UTF-16.
2. **Ask for evidence.** Let each rule's selection determine what it needs. Reuse the [pack's `FileInput` contract](architecture.md#capability-inventory) for metadata, bytes or text. Extend the [localization regression](../crates/lintpile-cli/tests/regression/required_inputs.rs): set the size budget below the read limit and grow the UTF-16LE archive from exactly the limit to just over it. Keep the size finding, report the missing bytes and protect the previous baseline. Restore the original bytes, then try a real repair. Test with and without a neighboring pack.
3. **Hand the example to another contributor.** Add a rule in a different pack using an existing input and fact. Can the author supply the decision, diagnostic and fixtures without editing the engine, cache, reporters or baseline logic? Test a hit and a near miss. Disconnect the check while keeping its ID registered and show that a [production path test](https://github.com/guykisel/lintpile/issues/1011) fails.

Use the [measurements below](#make-the-next-rule-easier-to-verify) to decide. If the example saves work without losing coverage or repeating analysis, teach it in the [rule guide](rule-authoring.md) and migrate compatible checks as they change. Otherwise keep the simpler path and record what got in the way.

## Make the next rule easier to verify

For [scoped parity](https://github.com/guykisel/lintpile/issues/73), remove and restore a required input in both full and scoped scans. Distinguish repair from unavailable evidence and out-of-scope findings. Try a forbidden import in a rule crate and a game project with an unchanged dependency.

Start with a mistake Lintpile can catch in its own code. For example, [splitting expression text](rule-audit.md#does-the-rule-reparse-an-expression-it-already-has) can mistake a quoted `===` for an operator. Replay the failure and a lookalike that should stay quiet. Then check a [sibling rule](rule-validation.md#finding-valuable-sibling-rules) that didn't supply the original example.

1. **Check that the test still runs.** [Seven new assertions](https://github.com/guykisel/lintpile/pull/764) protect [rule exclusions](https://github.com/guykisel/lintpile/issues/760). The [fixture inventory](../crates/lintpile-engine/src/rule_tests.rs) now reports a `.fixed` or `.unchanged` companion left behind when its input moves. Try moving both files together as a control.
2. **Check what the test can catch.** Keep the [C++ assertion examples](https://github.com/guykisel/lintpile/issues/770#issuecomment-8114548993) separate so an `EXPECT_EQ` call can't supply the file-wide trigger for `CHECK`. Remove one trigger or [alternative](https://github.com/guykisel/lintpile/issues/470) at a time. Before expanding the [rule audit](rule-audit.md#reading-branch-warnings), show which test fails when the rule misses a call.
3. **Check where the rule runs.** Pair [native registration checks](https://github.com/guykisel/lintpile/pull/758) with [path tests](https://github.com/guykisel/lintpile/pull/766). The [extracted INI reader](https://github.com/guykisel/lintpile/issues/761) and the architecture pack both forbid direct filesystem reads. Only the pack should trigger the warning about scanning syntax line by line. The [path regression](../crates/lintpile-cli/tests/regression/repository_policy.rs) places the same `text.lines()` loop in both. In a disposable copy, change `lintpile-arch` to `unreal-ini` in the [rule selector](../crates/lintpile-cli/rules/project/physical-line.yaml). The count stays the same, but the test should fail because the warning moved.
4. **Share evidence before sharing decisions.** Keep [packs independent](https://github.com/guykisel/lintpile/issues/583). Try the [existing operations](architecture.md#capability-inventory) in one pack first. For example, [Git LFS validation](https://github.com/guykisel/lintpile/issues/356#issuecomment-8112785910) needs the effective filter before the PNG check reduces attributes to a text conversion decision. Keep extra reads local to the consumer that needs them. Check that each pack works alone and that combined findings agree.

**Measure the next change.** Pick a sibling check that did not drive the implementation. Which steps did the new capability actually remove? [Check the current build](development.md#check-the-rule-you-just-edited) on a project rule and a game fixture. Compare [time to the first correct finding](https://github.com/guykisel/lintpile/issues/578) separately from full verification, review and integration. Record [edits outside the owning pack](https://github.com/guykisel/lintpile/issues/452) and repeated reads. Reject lost coverage. Keep the simpler implementation if sharing saves no work.

## Delivering changes together

Check the proposed project state first. Keep snapshot selection separate from rule logic so the same check can run on a working tree, staged files or a combined candidate. Report missing inputs rather than treating them as a clean result. Leave merge decisions to the integration workflow.

- **Test the whole candidate.** Three [Unity assembly changes](architecture-checks.md#checking-a-stack-of-assembly-changes) can form a cycle even when every pair passes. Try a [camera example](https://github.com/guykisel/lintpile/issues/771): start with clip planes at 0.3 and 1000. One edit moves the near plane to 50, another brings the far plane to 10. Flag the reversed interval, but accept 2 and 10.
- **Use history to explain a failure.** In a [fixture experiment](https://github.com/guykisel/lintpile/issues/772#issuecomment-8114549594), each edit kept one positive `ASSERT_EQ` example. Together they removed both. All 289 assertions still passed, even after deliberately disabling recognition of `ASSERT_EQ`. Compare the base, each change and the combined result only if that catches a missed problem or gives useful feedback earlier than checking the candidate alone. A disappearing warning can be an intended fix.

Keep [one owner for the combined outcome](concurrent-changes.md). [Compare independent fixtures with solo work](https://github.com/guykisel/lintpile/issues/744) on a cross-engine change. After restacking, recheck the [reviewed head and base](development.md#finishing-one-reviewed-pull-request), the cumulative change and [issue effects](https://github.com/guykisel/lintpile/issues/738). Measure rework and time to verified integration before changing queue policy.

Keep local test registration unless [repeated conflicts](https://github.com/guykisel/lintpile/issues/732) justify a change. Verify [test inventory](https://github.com/guykisel/lintpile/issues/266) before and after. Distinguish [commit retries](https://github.com/guykisel/lintpile/issues/690) from scanner cost.

The [Windows CI trial](https://github.com/guykisel/lintpile/issues/743) now uses [line tables](https://github.com/guykisel/lintpile/pull/746). The [staged Git retry](https://github.com/guykisel/lintpile/issues/759) passed on the same commit. Exclude that retry from timing comparisons. Compare complete jobs with the same diagnostics, targets and test coverage before claiming a speedup.
[Feature differences](https://github.com/guykisel/lintpile/issues/281) alone
don't show that a dependency was rebuilt.

## 1. Correctness and safe writes

The [autofix evaluation](research/autofix-validation.md) records the embedded-data regressions, the tests that catch them and open research questions. Use the [research workflow](research-workflow.md) to pursue a question before promoting it to a milestone.

- [x] Distinguish skipped oversized source from clean checks and expose an optional CI gate.
- [ ] Extend coverage to parse failures, missing required packs, unsupported snapshots and unavailable or stale target evidence.
- [ ] Record effective source, policy, pack and target identity before trusting incremental results or automatically pruning baselines.

- [ ] [Select pending Perforce changes](vcs-inputs.md#perforce) in a read-only check. Validate client mappings, moves and deletes. Treat shelved and submitted content separately.
- [x] [Distinguish parameters, direct local assignments and nested global declarations](rule-validation.md#worked-example) in the Python debugger rule.
- [ ] [Evaluate binding analysis](https://github.com/guykisel/lintpile/issues/76) for conditional assignments and module-level shadowing.

The CLI regression suite now covers debugger expressions, string whitespace, syntax regressions, oscillation, staged Git blobs, cache invalidation, duplicate baselines and configuration errors. Keep hooks check-only.

- [x] Share comment-aware suppression handling between checks and fixes. Cover Python and Rust literals, inline and block comments and the restricted fallback. An unmatched rule ID leaves unrelated findings visible.
- [ ] Report unused suppression IDs only when the relevant rules ran with complete inputs. For a comment listing two IDs where only one suppressed a finding, identify just the unused ID. Verify the same result on cache hits and withhold the warning when execution is unknown.
- [x] Compare full, explicit, cached, changed and staged architecture checks with unchanged dependencies. Document [staged input handling](architecture.md#execution).
- [ ] Extend comment fixtures to the remaining grammars. Test staged mode errors and measure the cost of reading unchanged manifests. Check scoped coverage for case collisions, [clones](rule-testing-strategy.md#compare-clone-checks-across-scopes) and asset references.
- [x] Preview validated fixes as a unified diff or agent report. Explain skipped, deferred and refused fixes.
- [x] Check interrupted checkout, read-only files and competing edits on Linux and Windows. Separately kill a writer after temporary-file sync and before replacement. This does not cover a race between the final check and the rename.

Exit when cached and uncached findings agree for identical inputs, scoped results match the corresponding projection of full analysis, missing required coverage is explicit and no refused file changes on disk.

## 2. Engineering quality

Use the [upstream fix replay pilot](upstream-replay.md) to distinguish missed checks from scanner failures.

- [ ] [Compare analyzer revisions](rule-testing-strategy.md#compare-analyzer-revisions) on pinned projects. Explain disappearing findings and report changes in source coverage separately.
- [ ] [Check execution modes](rule-testing-strategy.md#check-execution-modes) after edits and configuration changes. Extend the two-file control to mixed-language projects.
- [ ] [Evaluate analyzer tools](rule-testing-strategy.md#evaluate-analyzer-tools) with a focused test of edit preservation, a measured performance hotspot and a sample external report.
- [ ] [Review sibling rules](rule-validation.md#finding-valuable-sibling-rules) for scope errors and require positive and negative evidence before expanding coverage.
- [ ] [Review supply chain changes](quality-standards.md#supply-chain-review) with particular attention to newly introduced build scripts, procedural macros and CI tools.

- [x] Use project evidence for missing engine versions and expose the selected VCS, host and targets with `lintpile context`.
- [x] Add [dogfood checks](dogfood-research.md) for direct Cargo aliases, sibling name typos, library idioms, extensionless scripts and orphan conflict markers.
- [ ] Compare declared and resolved Cargo graphs per feature set. Evaluate identifier similarity on labeled fixes before extending it across files.
- [ ] Expand [CLI regressions](../crates/lintpile-cli/tests/regression.rs) to cover stable agent fields, SARIF consumer compatibility, non-ASCII columns and errors during discovery.
- [ ] Keep bounded arbitrary inputs for binary parsers alongside structured package cases. Add configuration parser cases and retain minimized failures.
- [ ] Keep the [bounded BuildGraph comparison](https://github.com/guykisel/lintpile/pull/740) separate from unfinished [edit](https://github.com/guykisel/lintpile/issues/179) and [package](https://github.com/guykisel/lintpile/issues/730) proofs. Measure each nightly proof and mutation run before setting budgets. Separate [unfinished symbolic unwinding](quality-standards.md#investigating-a-slow-proof) from solver time. Keep unwind checks enabled. Record which seeded mutations escaped and whether the failing assertion identifies the intended rule.
- [ ] Compare a maintained YAML parser with the current loader across scalar, tag, alias and multi-document cases. Adopt it only after diagnostics and fixtures agree.

Exit when clean Windows and Linux checkouts pass the [quality gates](quality-standards.md) and every behavior change has a regression case. Record native macOS results before claiming macOS host support. Test destination path policies independently of the host.

## 3. Performance and scalability

Before adopting an analysis framework, compare a real consumer against the [existing capabilities](architecture.md#capability-inventory). For cyclic target conditions, compare a finite set of active targets with a [fixed-point iterator](https://github.com/meta/SPARTA/blob/01a77a795bf021567865dc7062535be28962a3d8/rust/src/fixpoint_iter.rs). For repeated edits, try [incremental queries](https://salsa-rs.github.io/salsa/reference/algorithm.html) only after measuring repeated work in the same process. Require the same edge witnesses, findings and unknown inputs as the simple implementation, including after undo. Keep the simpler path if setup or invalidation costs erase the benefit.

- [ ] Demonstrate [million-file workspace support](large-workspaces.md#million-file-acceptance-tests) on a materialized tree and a mapped Perforce client. Verify cold scans and bounded incremental discovery against the same inputs.

See the [telemetry research and capture plan](telemetry-research.md) for measured gaps and sources.
See [change risks and search costs](change-risks-and-search.md) for candidate rules, local measurements and the decision on persistent indexing.

- [ ] [Measure staged Git batch reads](vcs-inputs.md#git) and evaluate blob-based cache reuse separately from working tree checks.

- [ ] [Test cache persistence and directory pruning](incremental-analysis.md) against unchanged runs, preserved timestamps, competing writers and nested includes. Count writes and visited entries before changing scheduling.
- [ ] [Compare eager and selective file classification](dogfood-research.md#what-hook-runners-can-teach-lintpile) on staged and working tree inputs. Verify cold and warm diagnostics and measure repeated reads before changing cache storage.

- [ ] Follow the [benchmark protocol](benchmarking.md) on a pinned corpus. Record new and resolved fingerprints, parser failures, peak memory and filesystem reads.
- [ ] Attribute trace spans by rule ID, then profile duplicate reads, token reuse and per-file glob compilation. Evaluate a database or daemon only after measuring the benefit.

Exit when release-build measurements support agreed budgets and optimization preserves findings.

## 4. Unreal validation

- [ ] [Generate structured package headers](rule-testing-strategy.md#generate-structured-package-headers) and check imports against the generated package contents across supported layouts.

See [game CI and cross-language analysis](game-ci-research.md) for BuildGraph macro expansion, studio C# tasks, content checks, multi-VCS snapshots and incremental build validation.

See the [Unreal source review](unreal-cook-research.md) for evidence on cook dependencies, class filters and asset inspection, and [build preflight research](game-build-preflight.md) for Unreal, Unity, Godot and artifact verification.


- [ ] [Tighten tick detection](project-auditor.md#experimental-matcher) for parameter names and deferred lambdas. Test conditional logging in editor and shipping builds before expanding performance rules.

- [x] Exercise the source-only Lyra target and infer its version from the engine build metadata.
- [ ] Review repeated INI keys against the engine's merged configuration and distinguish array entries from accidental overrides.
- [ ] Compare hard and soft dependencies to Asset Registry exports from versioned projects, including Lyra. Separate name-table candidates from confirmed edges and incomplete prefixes from corrupt packages.
- [ ] Test BuildGraph includes and conditions against preprocessed graphs. Measure false positives for reflected members, macro aliases and generic INI files.

Exit when precision and supported engine versions are documented per rule. Keep heuristic findings advisory in downstream configurations until then.

## 5. Distribution and integrations

See [CI and toolchain research](ci-toolchains.md) for Jenkins, GitHub Actions, TeamCity, Horde, vendored runtimes and cross-platform execution.

The [studio extension design](studio-extensions.md) covers private packs, VCS providers, reporters and optional upstream contribution. The [engine tools and console preflight review](engine-tools-and-consoles.md) identifies import formats, public checks and studio-only validation.

- [ ] Verify clean, offline release builds, runtime dependencies, license notices, checksums and binary-only operation.
- [ ] Verify extracted archives, including the embedded YAML sources, in dependency order before registry publication.
- [ ] Validate Perforce mappings and Lore paths against studio fixtures. Check editor and CI integrations against versioned output examples.

## 6. Additional engines and languages

See [player-facing text review](player-text-review.md) for shared content and localization checks across engine exports.

Use the [pinned Boss Room and Platformer samples](benchmarking.md#source-samples) as starting points. Expand coverage with Unity GUID metadata and Godot resource references before adding semantic rules. Require a named owner, representative fixtures and a measurable benefit for each new pack. Revisit SCIP ingestion, shaders, AngelScript, LSP and plugin hosting independently. Record cross-cutting choices in the [decision log](decisions.md).
