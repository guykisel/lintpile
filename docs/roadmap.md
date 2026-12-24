# Vetkit roadmap

The [December audit](project-audit-2026-12-23.md) records the original failures. The [README](../README.md) describes current behavior. Use the milestones below to decide when to change defaults.

The [product requirements and acceptance cases](requirements-review.md) connect these milestones across engines, VCS providers and CI. Resolve the coverage and snapshot questions before relying on new blocking checks.

## 1. Correctness and safe writes

- [x] Distinguish skipped oversized source from clean checks and expose an optional CI gate.
- [ ] Extend coverage to parse failures, missing required packs, unsupported snapshots and unavailable or stale target evidence.
- [ ] Record effective source, policy, pack and target identity before trusting incremental results or automatically pruning baselines.

The CLI regression suite now covers debugger expressions, string whitespace, syntax regressions, oscillation, staged Git blobs, cache invalidation, duplicate baselines and configuration errors. Keep hooks check-only.

- [ ] Make suppression parsing comment-aware in each supported language and cover unused directives.
- [ ] Compare scoped and full graph diagnostics with unchanged dependencies. Define how staged configuration, symlinks, submodules and unmerged paths are handled.
- [ ] Test write interruption, permissions and competing edits on Linux and Windows. Add a diff preview and explicit diagnostics for each refused fix.

Exit when cached and uncached findings agree for identical inputs, scoped results match the corresponding projection of full analysis, missing required coverage is explicit and no refused file changes on disk.

## 2. Engineering quality

- [ ] Expand [CLI regressions](../crates/vetkit-cli/tests/regression.rs) to cover stable agent fields, SARIF consumer compatibility, non-ASCII columns and errors during discovery.
- [ ] Exercise the mutation suite and Kani proofs in CI with reviewed budgets. Add bounded arbitrary input tests for custom configuration and binary parsers.
- [ ] Compare a maintained YAML parser with the current loader across scalar, tag, alias and multi-document cases. Adopt it only after diagnostics and fixtures agree.

Exit when clean Windows and Linux checkouts pass the [quality gates](quality-standards.md) and every behavior change has a regression case. Record native macOS results before claiming macOS host support. Test destination path policies independently of the host.

## 3. Performance and scalability

- [ ] Demonstrate [million-file workspace support](large-workspaces.md#million-file-acceptance-tests) on a materialized tree and a mapped Perforce client. Verify cold scans and bounded incremental discovery against the same inputs.

See the [telemetry research and capture plan](telemetry-research.md) for measured gaps and sources.
See [change risks and search costs](change-risks-and-search.md) for candidate rules, local measurements and the decision on persistent indexing.

- [ ] Follow the [benchmark protocol](benchmarking.md) on a pinned corpus. Record new and resolved fingerprints, parser failures, peak memory and filesystem reads.
- [ ] Attribute trace spans by rule ID, then profile duplicate reads, token reuse and per-file glob compilation. Evaluate a database or daemon only after measuring the benefit.

Exit when release-build measurements support agreed budgets and optimization preserves findings.

## 4. Unreal validation

See [game CI and cross-language analysis](game-ci-research.md) for BuildGraph macro expansion, studio C# tasks, content checks, multi-VCS snapshots and incremental build validation.

See the [Unreal source review](unreal-cook-research.md) for evidence on cook dependencies, class filters and asset inspection, and [build preflight research](game-build-preflight.md) for Unreal, Unity, Godot and artifact verification.

- [ ] Compare hard and soft dependencies to Asset Registry exports from versioned projects, including Lyra. Separate name-table candidates from confirmed edges and incomplete prefixes from corrupt packages.
- [ ] Test BuildGraph includes and conditions against preprocessed graphs. Measure false positives for reflected members, macro aliases and generic INI files.

Exit when precision and supported engine versions are documented per rule. Keep heuristic findings advisory in downstream configurations until then.

## 5. Distribution and integrations

See [CI and toolchain research](ci-toolchains.md) for Jenkins, GitHub Actions, TeamCity, Horde, vendored runtimes and cross-platform execution.

The [studio extension design](studio-extensions.md) covers private packs, VCS providers, reporters and optional upstream contribution. The [engine tools and console preflight review](engine-tools-and-consoles.md) identifies import formats, public checks and studio-only validation.

- [ ] Verify clean, offline release builds, runtime dependencies, license notices, checksums and binary-only operation.
- [ ] Put embedded YAML in a distributable crate and verify extracted archives in dependency order before registry publication.
- [ ] Validate Perforce mappings and Lore paths against studio fixtures. Check editor and CI integrations against versioned output examples.

## 6. Additional engines and languages

See [player-facing text review](player-text-review.md) for shared content and localization checks across engine exports.

Start with a small Unity GUID or Godot resource corpus. Require a named owner, representative fixtures and a measurable benefit for each new pack. Revisit SCIP ingestion, shaders, AngelScript, LSP and plugin hosting independently. Record cross-cutting choices in the [decision log](decisions.md).
