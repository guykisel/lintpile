# Architecture

The umbrella CLI selects packs at compile time. A standalone binary supplies one pack to the same application runner. The runner owns argument parsing, configuration, policy and exit status.

See [studio extensions](studio-extensions.md) for tested customization paths and proposed provider and reporter interfaces.

```mermaid
flowchart TD
    CLI["Umbrella or standalone binary"] --> App["vetkit-app"]
    App --> Engine["vetkit-engine"]
    App --> Output["vetkit-output"]
    Engine --> VCS["vetkit-vcs"]
    Engine --> Telemetry["vetkit-telemetry"]
    Engine --> Contract["vetkit-core contracts"]
    Packs["files · yaml · arch · unreal"] -->|implement Linter| Contract
    CLI -->|register packs| Packs
```

## Execution

The [product requirements](requirements-review.md) govern coverage, reproducibility, offline operation, data handling and target-specific evidence. A policy pass alone cannot establish completeness. Each linter can declare expected source paths through `Linter::expects_source` so skipped text reads are visible independently of diagnostics.

Vetkit must support workspaces containing at least one million files. With a current snapshot and a complete change list, routine checks should scale with the change and affected dependencies. The [scale acceptance tests](large-workspaces.md#million-file-acceptance-tests) define what must be demonstrated. This remains an unverified requirement.

1. Load the nearest configuration or explicit override. Resolve parent tables in order and overlay the child. Arrays replace prior values. Reject cycles and unknown configuration fields.
2. Compile embedded YAML, then apply local overrides. Select explicit paths, a VCS scope or the whole root. Git staged checks use temporary copies of selected index blobs. Rendering reads the same copies. Policy and rule definitions still come from the working tree.
3. Analyze files in parallel using a [file context](../crates/vetkit-core/src/rule.rs). File caching includes configuration, enabled linter keys, executable metadata, content and selected filesystem metadata. A scoped run keeps unrelated entries. Staged checks and fixes bypass the cache.
4. Apply per-file suppression and severity rules. Workspace linters receive summaries and a read-only filesystem. Recompute workspace findings over selected files. A partial scan can miss a cross-file cycle.
5. Filter baseline occurrences, order diagnostics, then render human, agent, JSON, GitHub or SARIF output. Severity, confidence, category and shadow mode determine the check exit status.

## Boundaries

See [architecture checks for game projects](architecture-checks.md) for measured limitations, proposed policies and release evidence.

[Core](../crates/vetkit-core/src/lib.rs) has no Vetkit dependencies. Native pack code reads only the supplied contexts. [YAML loading](../crates/vetkit-yaml/src/lib.rs) reads rule definitions at construction. The [engine](../crates/vetkit-engine/src/lib.rs) owns file writes. An optional standalone binary may depend on the app. Check new edges in [workspace policy](../vetkit.toml) and inspect optional, renamed and target-specific dependencies manually.

Fixes are validated per file. See [quality standards](quality-standards.md) for the write contract and [decisions](decisions.md) for design rationale.
