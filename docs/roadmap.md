# Lintpile roadmap

The [December audit](project-audit-2026-12-23.md) records the original failures. The [README](../README.md) describes current behavior. Use the milestones below to decide when to change defaults.

The [product requirements and acceptance cases](requirements-review.md) connect these milestones across engines, VCS providers and CI. Resolve the coverage and snapshot questions before relying on new blocking checks.

The [static analysis experiments](research/static-analysis.md) start with BuildGraph conditions and a C++ literal comparison. Use their controls to decide whether a shared representation would help with change review or calls through helpers. Keep convention mining exploratory until reviewers assess held-out examples.

## Which change to pick next

Keep write safety and incomplete results first: [wrong-file selection](https://github.com/guykisel/lintpile/issues/681), [competing writes](https://github.com/guykisel/lintpile/issues/99), [interruption](https://github.com/guykisel/lintpile/issues/177), [missing inputs](https://github.com/guykisel/lintpile/issues/174) and [scoped parity](https://github.com/guykisel/lintpile/issues/73).
Check for [ambiguous module identities](https://github.com/guykisel/lintpile/issues/498) before trusting a clean graph. [SARIF now withholds unsafe replacements](https://github.com/guykisel/lintpile/pull/736); retain the finding when a fix is withheld. For independent work, prioritize obstacles that recur across rule changes:

1. [Check the current build](development.md#check-the-rule-you-just-edited). Measure [time to the first correct finding](https://github.com/guykisel/lintpile/issues/578) separately from full verification, review and integration. Pair a project rule with a game fixture. Investigate [Windows commit retries](https://github.com/guykisel/lintpile/issues/690) before optimizing the scanner.
2. Keep [rule packs independent](https://github.com/guykisel/lintpile/issues/583). Look for [changes that require unrelated edits](https://github.com/guykisel/lintpile/issues/452) before adding a shared registry. Check that each pack still works alone and that combined findings agree. Keep local test registration unless [repeated insertion conflicts](https://github.com/guykisel/lintpile/issues/732) justify a change. Verify [test inventory](https://github.com/guykisel/lintpile/issues/266) before and after.
3. Challenge tests with [alternative deletion](https://github.com/guykisel/lintpile/issues/470) and the [bounded BuildGraph comparison](https://github.com/guykisel/lintpile/pull/740). Resolve unfinished [edit](https://github.com/guykisel/lintpile/issues/179) and [package](https://github.com/guykisel/lintpile/issues/730) proofs before expanding their claims.

## Delivering changes together

Use [one owner for the combined outcome](concurrent-changes.md), not one large PR.
[Compare independent fixtures with solo work](https://github.com/guykisel/lintpile/issues/744)
on a cross-engine change. Check the [whole dependency change](architecture-checks.md#checking-a-stack-of-assembly-changes)
and [reviewed head and base](development.md#finishing-one-reviewed-pull-request)
after restacking. Verify [issue effects](https://github.com/guykisel/lintpile/issues/738) separately.

For faster integration, start with [Windows CI measurements](https://github.com/guykisel/lintpile/issues/743).
Windows finished last in 12 sampled PR runs. Test line tables before adding
a cache or changing job boundaries. Compare complete hosted jobs, including
startup and cleanup, and keep the same diagnostics, targets and test coverage.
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
- [ ] Confirm interrupted checkout, read-only files and competing edits on both Linux and Windows. Exercise process termination during replacement separately.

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
- [ ] Measure each nightly proof and mutation run before setting budgets. Separate [unfinished symbolic unwinding](quality-standards.md#investigating-a-slow-proof) from solver time. Keep unwind checks enabled. Record which seeded mutations escaped and whether the failing assertion identifies the intended rule.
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
