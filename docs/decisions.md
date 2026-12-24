# Engineering decisions

These choices describe current behavior. Revisit them with measured evidence and record the date, trade-offs and migration steps when changing direction.

## 2026-12-23 · Shared analysis across engines and CI providers

Accepted direction for future work. Share cross-language definition and reference resolution, CI job and artifact relationships, destination filesystem profiles and host toolchain validation. Keep parsing and version-specific behavior with each adapter. Model unknown coverage explicitly and preserve the locations of both sides of a relationship. A job dependency alone cannot establish that an artifact reached a different worker.

Exercise the design first with [BuildGraph XML and C#](game-ci-research.md) and [CI toolchains](ci-toolchains.md). Verify reuse against a second engine and equivalent snapshots from multiple providers before widening the common interface. Keep studio-specific rules, VCS integration and presentation independently replaceable. See [extension boundaries](studio-extensions.md). The default CLI does not yet expose all these extension points.

## 2026-12-23 · Two rule tiers

Keep declarative AST rules for local syntax and native packs for metadata, binary formats and graphs. Share diagnostic types and the CLI runner. This keeps most rules easy to vendor while allowing reduced builds without parser dependencies. Revisit if a new pack requires sharing mutable analysis state.

## 2026-12-23 · Explicit write intent

Local hooks check files. Applying fixes requires an explicit command. The audit demonstrated that valid syntax and convergence can coexist with a changed result. Keep context-sensitive debugger rewrites disabled and classify trailing-space removal as unsafe. Reconsider individual edits when fixtures establish behavioral equivalence.

## 2026-12-23 · Staged inputs

Read selected Git index blobs into a temporary directory for analysis and report snippets. This preserves partially staged content at the cost of disk space and subprocesses. Configuration still comes from the checkout. Staged writes are refused. Profile larger commits before adding batch object reads.

## 2026-12-23 · Binary distribution first

Support builds from the workspace and test the portable executable in isolation. Registry packaging remains a separate milestone because embedded files must travel with their crate. Keep the fast local hk workflow and the downstream pre-commit manifest independent.
