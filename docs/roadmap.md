# Vetkit roadmap

The [December audit](project-audit-2026-12-23.md) records the original failures. The [README](../README.md) describes current behavior. Use the milestones below to decide when to change defaults.

## 1. Correctness and safe writes

- [ ] [Select pending Perforce changes](vcs-inputs.md#perforce) in a read-only check. Validate client mappings, moves and deletes. Treat shelved and submitted content separately.
- [ ] [Check name binding](rule-validation.md#worked-example) before reporting Python debugger calls through shadowed parameters.

The CLI regression suite now covers debugger expressions, string whitespace, syntax regressions, oscillation, staged Git blobs, cache invalidation, duplicate baselines and configuration errors. Keep hooks check-only.

- [x] Share comment-aware suppression handling between checks and fixes. Cover Python and Rust literals, inline and block comments, unused rule IDs and the restricted fallback.
- [x] Compare full, explicit, cached, changed and staged architecture checks with unchanged dependencies. Document [staged input handling](architecture.md#execution).
- [ ] Extend comment fixtures to the remaining grammars and decide how to report unused directives. Test staged mode errors and measure the cost of reading unchanged manifests. Check scoped coverage for case collisions, clones and asset references.
- [ ] Test write interruption, permissions and competing edits on Linux and Windows. Add a diff preview and explicit diagnostics for each refused fix.

Exit when clean, cached and scoped runs agree for the same inputs and no refused file changes on disk.

## 2. Engineering quality

- [ ] [Review sibling rules](rule-validation.md#finding-valuable-sibling-rules) for scope errors and require positive and negative evidence before expanding coverage.
- [ ] [Review supply chain changes](quality-standards.md#supply-chain-review) with particular attention to newly introduced build scripts, procedural macros and CI tools.

- [x] Use project evidence for missing engine versions and expose the selected VCS, host and targets with `vetkit context`.
- [x] Add [dogfood checks](dogfood-research.md) for direct Cargo aliases, sibling name typos, library idioms, extensionless scripts and orphan conflict markers.
- [ ] Compare declared and resolved Cargo graphs per feature set. Evaluate identifier similarity on labeled fixes before extending it across files.
- [ ] Expand [CLI regressions](../crates/vetkit-cli/tests/regression.rs) to cover stable agent fields, SARIF consumer compatibility, non-ASCII columns and errors during discovery.
- [ ] Measure per-package nightly Kani jobs and mutation runs before setting budgets. Add bounded arbitrary input tests for custom configuration and binary parsers.
- [ ] Compare a maintained YAML parser with the current loader across scalar, tag, alias and multi-document cases. Adopt it only after diagnostics and fixtures agree.

Exit when clean Windows and Linux checkouts pass the [quality gates](quality-standards.md) and every behavior change has a regression case.

## 3. Performance and scalability

- [ ] [Measure staged Git batch reads](vcs-inputs.md#git) and evaluate blob-based cache reuse separately from working tree checks.

- [ ] [Test cache persistence and directory pruning](incremental-analysis.md) against unchanged runs, preserved timestamps, competing writers and nested includes. Count writes and visited entries before changing scheduling.
- [ ] [Compare eager and selective file classification](dogfood-research.md#what-hook-runners-can-teach-vetkit) on staged and working tree inputs. Verify cold and warm diagnostics and measure repeated reads before changing cache storage.

- [ ] Follow the [benchmark protocol](benchmarking.md) on a pinned corpus. Record new and resolved fingerprints, parser failures, peak memory and filesystem reads.
- [ ] Attribute trace spans by rule ID, then profile duplicate reads, token reuse and per-file glob compilation. Evaluate a database or daemon only after measuring the benefit.

Exit when release-build measurements support agreed budgets and optimization preserves findings.

## 4. Unreal validation

- [ ] [Tighten tick detection](project-auditor.md#experimental-matcher) for parameter names and deferred lambdas. Test conditional logging in editor and shipping builds before expanding performance rules.

- [x] Exercise the source-only Lyra target and infer its version from the engine build metadata.
- [ ] Review repeated INI keys against the engine's merged configuration and distinguish array entries from accidental overrides.
- [ ] Compare hard and soft dependencies to Asset Registry exports from versioned projects, including Lyra. Separate name-table candidates from confirmed edges and incomplete prefixes from corrupt packages.
- [ ] Test BuildGraph includes and conditions against preprocessed graphs. Measure false positives for reflected members, macro aliases and generic INI files.

Exit when precision and supported engine versions are documented per rule. Keep heuristic findings advisory in downstream configurations until then.

## 5. Distribution and integrations

- [ ] Verify clean, offline release builds, runtime dependencies, license notices, checksums and binary-only operation.
- [ ] Put embedded YAML in a distributable crate and verify extracted archives in dependency order before registry publication.
- [ ] Validate Perforce mappings and Lore paths against studio fixtures. Check editor and CI integrations against versioned output examples.

## 6. Additional engines and languages

Use the [pinned Boss Room and Platformer samples](benchmarking.md#source-samples) as starting points. Expand coverage with Unity GUID metadata and Godot resource references before adding semantic rules. Require a named owner, representative fixtures and a measurable benefit for each new pack. Revisit SCIP ingestion, shaders, AngelScript, LSP and plugin hosting independently. Record cross-cutting choices in the [decision log](decisions.md).
