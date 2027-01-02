# Engineering decisions

Use the [project principles](principles.md) to evaluate alternatives and explain trade-offs.

These records include both implemented behavior and accepted directions for future work. Check the [CLI guide](cli.md) for current capabilities. Revisit decisions with measured evidence and record the date, trade-offs and migration steps when changing direction.

## 2026-12-23 · Shared analysis across engines and CI providers

Accepted direction for future work. Share cross-language definition and reference resolution, CI job and artifact relationships, destination filesystem profiles and host toolchain validation. Keep parsing and version-specific behavior with each adapter. Model unknown coverage explicitly and preserve the locations of both sides of a relationship. A job dependency alone cannot establish that an artifact reached a different worker.

Exercise the design first with [BuildGraph XML and C#](game-ci-research.md) and [CI toolchains](ci-toolchains.md). Verify reuse against a second engine and equivalent snapshots from multiple providers before widening the common interface. Keep studio-specific rules, VCS integration and presentation independently replaceable. See [extension boundaries](studio-extensions.md). The default CLI does not yet expose all these extension points.

### Evidence for widening the interface

Use the [static analysis experiments](research/static-analysis.md) to test the shared analysis direction. Keep the first implementation local to its pack. Before sharing a representation, show that two consumers agree on identity, snapshot, target and missing evidence. Before adding a query engine or persistent store, compare a specific workload with the existing implementation and verify identical findings and coverage. No storage format or query language has been selected for a general fact store.

Two examples illustrate the boundary. Reuse [Python call observations](incremental-analysis.md#reuse-python-calls-between-checks) or [Unreal header imports](incremental-analysis.md#reuse-unreal-header-imports-between-checks), not a verdict about the current project. In the [package regression](../crates/lintpile-cli/tests/regression/scoped_comparison/packages.rs), changing only C grows the cycle containing unchanged A and B. A proposal that saves work but reuses the old group fails even if the short witness still looks right. Compare [queryable occurrences](https://github.com/guykisel/lintpile/issues/1533) separately from [automatic persistence](https://github.com/guykisel/lintpile/issues/1534).

## 2026-12-23 · Two rule tiers

Keep declarative AST rules for local syntax and native packs for metadata, binary formats and graphs. Share diagnostic types and the CLI runner. This keeps most rules easy to vendor while allowing reduced builds without parser dependencies. Revisit if a new pack requires sharing mutable analysis state.

## 2026-12-30 · Declarative rule contract

Keep YAML as the supported rule format. The boundary applies to any future frontend: **authors describe violations; the engine computes evidence and controls execution.** A pattern can match a loop without giving the author a loop to run.

- **Select and combine.** Allow structural patterns, captures, relationships, boolean conditions, shared matchers, target filters and typed, read-only evidence. Keep analysis algorithms, scheduling and caches in Rust. Rules cannot depend on another rule running first or emitting a finding.
- **Traverse, don't program.** Engine-defined traversal is allowed. A matcher can recognize successively nested parentheses by matching a child against the same utility. That is different from an author-controlled loop. Do not add arbitrary recursion, mutable variables, statement sequences, callbacks or dynamic evaluation.
- **Keep inputs explicit.** No rule-controlled file reads, environment access, clock, network, process execution or plugin loading. Use the supplied snapshot and declared configuration. The same inputs must produce the same findings regardless of cache state or which unrelated rules are enabled.
- **Require evidence.** Validate operations and their applicable inputs at load time. For native facts, distinguish unavailable evidence from a negative answer. Negation must not turn uncertainty into proof. The [Python guard](rule-authoring.md#filter-python-calls-by-declaration) accepts only positive evidence.
- **Declare outputs.** Allow diagnostics, capture transformations and proposed replacements, never direct writes. The engine owns [fix safety](quality-standards.md#what-qualifies-as-safe) and explicit write intent.

### Enforcement and review

The [loader](../crates/lintpile-smells/src/lib.rs) reads Lintpile metadata and passes the remaining YAML to `ast-grep-config`. It [compiles](../crates/lintpile-syntax/src/utilities.rs) matchers for [execution with ast-grep-core](../crates/lintpile-smells/src/scan.rs). Reuse upstream declarative capabilities unless a concrete conflict justifies a restriction. Do not reject a feature just because a simpler matcher exists.

[Contract tests](../crates/lintpile-smells/src/rule_profile.rs) require review when fields change on the rule document, matcher core, selector, rewriter or Lintpile extension. They exercise unknown operation keys and legal lookalikes. They do **not** detect every new meaning inside an existing field or guarantee termination or cost bounds. Review those on dependency updates. For new operations, identify who bounds the work, what happens on exhaustion and how to test that incomplete analysis cannot authorize an edit. Do not pass off an audit warning as a loading restriction.

### When to revisit YAML

First compare a local selector, a shared utility and a typed fact on two real policies. If authoring still obscures the decision, compare another frontend on the same fixtures, including rejected inputs, spans, edits, startup and distribution costs. An external generator is a separate trusted step. Scanning a checkout must never opt into executing its scripts.

## 2026-12-23 · Explicit write intent

Local hooks check files. Applying fixes requires an explicit command. The audit demonstrated that valid syntax and convergence can coexist with a changed result. Keep context-sensitive debugger rewrites disabled and classify trailing-space removal as unsafe. Reconsider individual edits when fixtures establish behavioral equivalence.

## 2026-12-24 · Staged inputs

Resolve project policy and related manifests from the [proposed Git snapshot](vcs-inputs.md#git) so unstaged edits cannot silently change the default check. Stage new policy files or use an explicit configuration override to select working-tree policy. Reading blobs into a temporary directory keeps analysis and snippets consistent at the cost of disk space and subprocesses. Staged writes are refused. Profile larger commits before adding batch object reads.

## 2026-12-23 · Binary distribution first

Support builds from the workspace and test the portable executable in isolation. Registry packaging remains a separate milestone because embedded files must travel with their crate. Keep the fast local hk workflow and the downstream pre-commit manifest independent.
