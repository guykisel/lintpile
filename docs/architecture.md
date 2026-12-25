# Architecture

The [project principles](principles.md) guide design and review. This page describes how the current implementation works.

The umbrella CLI selects packs at compile time. A standalone binary supplies one pack to the same application runner. The runner owns argument parsing, configuration, policy and exit status.

See [studio extensions](studio-extensions.md) for tested customization paths and proposed provider and reporter interfaces.

For proposed cross-pack analysis, see the [shared analysis decision](decisions.md#evidence-for-widening-the-interface) and [experiments](research/static-analysis.md). The diagram shows the current crate boundaries. Packs read through their contexts and the engine owns scheduling and cache persistence.

```mermaid
flowchart TD
    CLI["Umbrella or standalone binary"] --> App["lintpile-app"]
    App --> Engine["lintpile-engine"]
    App --> Output["lintpile-output"]
    Engine --> VCS["lintpile-vcs"]
    Engine --> Telemetry["lintpile-telemetry"]
    Engine --> Contract["lintpile-core contracts"]
    Packs["files · smells · arch · unreal"] -->|implement Linter| Contract
    CLI -->|register packs| Packs
```

Group checks by subject, not implementation language. [Smells](../crates/lintpile-smells/src) owns cross-language patterns, clone detection and structural checks. [Unreal C++](../crates/lintpile-unreal/src/cpp) owns its Rust checks and its adjacent patterns and fixtures. The patterns form a dependency-free Cargo package so the standalone smells binary can embed them without linking native Unreal analysis. Repository-only policy stays in the CLI.

The Cargo package is now `lintpile-smells`. The `yaml` CLI feature, linter key and `[linters.yaml]` settings still select the same checks and project overrides. Built-in origin names are logical pack paths, not checkout paths. `smells/unreal-unimplemented-macro` now originates in `unreal/unimplemented.yaml` and requires an Unreal target. Its category is `smell` and its tags include `unreal`: a single finding can belong to both groups. The category and tags describe the check; `requires` determines where it runs.

## Execution

The [product requirements](requirements-review.md) govern coverage, reproducibility, offline operation, data handling and target-specific evidence. A policy pass alone cannot establish completeness. Each linter can declare expected source paths through `Linter::expects_source` so skipped text reads are visible independently of diagnostics.

Lintpile must support workspaces containing at least one million files. With a current snapshot and a complete change list, routine checks should scale with the change and affected dependencies. The [scale acceptance tests](large-workspaces.md#million-file-acceptance-tests) define what must be demonstrated. This remains an unverified requirement.

See [scoped input identity](vcs-inputs.md) for Git index semantics and proposed Perforce changelist support.

1. Load the nearest configuration or explicit override. Resolve parent tables in order and overlay the child. Arrays replace prior values. Reject cycles and unknown configuration fields.
2. Compile embedded YAML, then apply local overrides. Select explicit paths, a VCS scope or the whole root. For [Git staged checks](vcs-inputs.md#git), resolve project policy, rules and graph inputs from the proposed snapshot by default. Explicit configuration can select working-tree policy. Analysis and rendering share temporary copies of selected blobs. Reject unmerged entries and unsupported selected modes.
3. Analyze files in parallel using a [file context](../crates/lintpile-core/src/rule.rs). File caching includes configuration, enabled linter keys, executable metadata, content and selected filesystem metadata. Relative cache directories resolve from the project root. Exclude the current cache file from analysis. A scoped run keeps unrelated entries. Staged checks and fixes bypass the cache.
4. Apply per-file suppression and severity rules. Checks and fix passes share the same comment parser. Workspace linters receive summaries and a read-only filesystem. When the selection includes a module manifest, the architecture pack also reads unchanged manifests allowed by workspace filters. Keep findings with a selected primary or related path and workspace-wide coupling findings. Context files stay outside file counts, cache updates and fixes. Other workspace checks use only the selection.
5. Filter baseline occurrences, order diagnostics, then render human, agent, JSON, GitHub or SARIF output. Severity, confidence, category and shadow mode determine the check exit status.

## Autofix previews and writes

Both modes run the same suppression, baseline, edit selection and syntax checks on every pass. A malformed group fails the file. If two valid groups overlap, the later group waits for reanalysis. Only a fixed point qualifies for a patch or a write. The engine compares the original bytes with the final bytes for previews. Intermediate versions stay out of the report.

The CLI uses `Engine::run_with_fix_report` to retain successful files and structured refusals together. `Engine::run` turns refusals into errors for existing callers. Previews skip checkout and replacement, so a successful preview cannot guarantee write permission. For writes, the engine syncs a temporary file beside the target, asks the VCS to prepare the target, copies permissions and checks the source fingerprint again before replacement. A concurrent change between the last check and the rename can still race with the write.

## Project discovery

The configuration directory is the project root. Without configuration use the current directory. Run `lintpile context` there to audit the decision. Host OS and architecture describe the running binary. A Windows host can still target Linux. Host detection never changes checkout line endings or narrows target platforms.

- VCS selection follows CLI override, workspace setting, then the closest marker walking upward. At equal depth Lore wins over Git, then Perforce. Git worktree files count. Perforce accepts a [P4CONFIG filename](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/P4CONFIG.html), `.p4config` or `p4config.txt`. A nonempty `P4CLIENT` is the last fallback before filesystem mode. Discovery works offline.
- A single root [Unreal descriptor](https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/Projects/FProjectDescriptor) supplies a numeric engine association and top-level target platforms. An empty association permits the source engine's `Engine/Build/Build.version` up to a Git or conventional Perforce root. Plugin allowlists do not define the game's platform list. An empty list means no explicit project list. Multiple descriptors, custom associations and unreadable files produce context warnings.
- Unity uses the numeric portion of `m_EditorVersion` in `ProjectSettings/ProjectVersion.txt`. Godot uses the first numeric feature in the standard `project.godot` feature array. This describes the project's compatibility declaration. Format version alone is insufficient.
- Descriptor reads are limited to 1 MiB each. Only missing targets are inferred. Explicit keys win case-insensitively. Set `detect_targets = false` under `[workspace]` to rely on configured targets. Corpus scans infer each target separately while retaining repository policy. Staged checks use working-tree project settings, like the rest of the policy.

## Boundaries

See [architecture checks for game projects](architecture-checks.md) for measured limitations, proposed policies and release evidence.

[Core](../crates/lintpile-core/src/lib.rs) has no Lintpile dependencies. Native pack code reads only the supplied contexts. [YAML loading](../crates/lintpile-smells/src/lib.rs) reads rule definitions at construction. The [engine](../crates/lintpile-engine/src/lib.rs) owns file writes. An optional standalone binary may depend on the app. Check new edges in [workspace policy](../lintpile.toml) and inspect optional, renamed and target-specific dependencies manually.

Fixes are validated per file. See [quality standards](quality-standards.md) for the write contract and [decisions](decisions.md) for design rationale.
