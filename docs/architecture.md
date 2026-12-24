# Architecture

The umbrella CLI selects packs at compile time. A standalone binary supplies one pack to the same application runner. The runner owns argument parsing, configuration, policy and exit status.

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

1. Load the nearest configuration or explicit override. Resolve parent tables in order and overlay the child. Arrays replace prior values. Reject cycles and unknown configuration fields.
2. Compile embedded YAML, then apply local overrides. Select explicit paths, a VCS scope or the whole root. Git staged checks use temporary copies of selected index blobs and any unchanged manifests needed for architecture checks. Rendering reads the same copies. Policy and rule definitions still come from the working tree. Skip submodules and reject unmerged entries and symlinks in the staged inputs.
3. Analyze files in parallel using a [file context](../crates/vetkit-core/src/rule.rs). File caching includes configuration, enabled linter keys, executable metadata, content and selected filesystem metadata. Relative cache directories resolve from the project root. Exclude the current cache file from analysis. A scoped run keeps unrelated entries. Staged checks and fixes bypass the cache.
4. Apply per-file suppression and severity rules. Checks and fix passes share the same comment parser. Workspace linters receive summaries and a read-only filesystem. When the selection includes a module manifest, the architecture pack also reads unchanged manifests allowed by workspace filters. Keep findings with a selected primary or related path and workspace-wide coupling findings. Context files stay outside file counts, cache updates and fixes. Other workspace checks use only the selection.
5. Filter baseline occurrences, order diagnostics, then render human, agent, JSON, GitHub or SARIF output. Severity, confidence, category and shadow mode determine the check exit status.

## Boundaries

[Core](../crates/vetkit-core/src/lib.rs) has no Vetkit dependencies. Native pack code reads only the supplied contexts. [YAML loading](../crates/vetkit-yaml/src/lib.rs) reads rule definitions at construction. The [engine](../crates/vetkit-engine/src/lib.rs) owns file writes. An optional standalone binary may depend on the app. Check new edges in [workspace policy](../vetkit.toml) and inspect optional, renamed and target-specific dependencies manually.

Fixes are validated per file. See [quality standards](quality-standards.md) for the write contract and [decisions](decisions.md) for design rationale.
