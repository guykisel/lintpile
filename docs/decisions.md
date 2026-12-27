# Engineering decisions

Use the [project principles](principles.md) to evaluate alternatives and explain trade-offs.

These records include both implemented behavior and accepted directions for future work. Check the [CLI guide](cli.md) for current capabilities. Revisit decisions with measured evidence and record the date, trade-offs and migration steps when changing direction.

## 2026-12-23 · Shared analysis across engines and CI providers

Accepted direction for future work. Share cross-language definition and reference resolution, CI job and artifact relationships, destination filesystem profiles and host toolchain validation. Keep parsing and version-specific behavior with each adapter. Model unknown coverage explicitly and preserve the locations of both sides of a relationship. A job dependency alone cannot establish that an artifact reached a different worker.

Exercise the design first with [BuildGraph XML and C#](game-ci-research.md) and [CI toolchains](ci-toolchains.md). Verify reuse against a second engine and equivalent snapshots from multiple providers before widening the common interface. Keep studio-specific rules, VCS integration and presentation independently replaceable. See [extension boundaries](studio-extensions.md). The default CLI does not yet expose all these extension points.

### Evidence for widening the interface

Use the [static analysis experiments](research/static-analysis.md) to test the shared analysis direction. Keep the first implementation local to its pack. Before sharing a representation, show that two consumers agree on identity, snapshot, target and missing evidence. Before adding a query engine or persistent store, compare a specific workload with the existing implementation and verify identical findings and coverage. No storage format or query language has been selected.

## 2026-12-23 · Two rule tiers

Keep declarative AST rules for local syntax and native packs for metadata, binary formats and graphs. Share diagnostic types and the CLI runner. This keeps most rules easy to vendor while allowing reduced builds without parser dependencies. Revisit if a new pack requires sharing mutable analysis state.

### When to revisit YAML

The [JavaScript console rule](../crates/lintpile-smells/src/patterns/js-smells.yaml) already nests several matchers to exclude locally declared names. If another rule needs the same scope analysis, implement it once in Rust. Keep loops, mutable state and custom control flow out of YAML.

Revisit scripting if several packs need reusable helpers that are awkward to express as structural patterns. Compare Python authoring that emits existing rule data with an embedded Lua runtime. Require equivalent diagnostics on the same golden fixtures, measure startup and distribution costs, and define runtime limits for executable rules. Loading executable rules must require explicit trust from the caller. Scanning a repository must never opt into running its scripts.

## 2026-12-23 · Explicit write intent

Local hooks check files. Applying fixes requires an explicit command. The audit demonstrated that valid syntax and convergence can coexist with a changed result. Keep context-sensitive debugger rewrites disabled and classify trailing-space removal as unsafe. Reconsider individual edits when fixtures establish behavioral equivalence.

## 2026-12-24 · Staged inputs

Resolve project policy and related manifests from the [proposed Git snapshot](vcs-inputs.md#git) so unstaged edits cannot silently change the default check. Stage new policy files or use an explicit configuration override to select working-tree policy. Reading blobs into a temporary directory keeps analysis and snippets consistent at the cost of disk space and subprocesses. Staged writes are refused. Profile larger commits before adding batch object reads.

## 2026-12-23 · Binary distribution first

Support builds from the workspace and test the portable executable in isolation. Registry packaging remains a separate milestone because embedded files must travel with their crate. Keep the fast local hk workflow and the downstream pre-commit manifest independent.
