# Architecture

The [project principles](principles.md) guide design and review. This page describes how the current implementation works.

The umbrella CLI forwards its features to the [stock library](../crates/lintpile/src/lib.rs) and passes its pack factory to the application. A standalone binary supplies one pack to the same application.
`lintpile-app` handles arguments, environment overrides, rendering, telemetry
writes and exit status. The [project runner](../crates/lintpile-runner/src/lib.rs)
resolves the configuration, provider and baseline, builds the host-supplied
packs and evaluates check policy. It keeps staged policy and input snapshots
alive for rendering. The check decision is in `result.metrics.enforcement`;
calling `Engine::run` directly still leaves policy unevaluated.

See [studio extensions](studio-extensions.md) for tested customization paths and proposed provider and reporter interfaces.

For proposed cross-pack analysis, see the [shared analysis decision](decisions.md#evidence-for-widening-the-interface) and [experiments](research/static-analysis.md). The diagram shows the current crate boundaries. Packs read through their contexts and the engine owns scheduling and cache persistence.

```mermaid
flowchart TD
    CLI["Umbrella or standalone binary"] --> App["lintpile-app"]
    App --> Runner["lintpile-runner"]
    Runner --> Engine["lintpile-engine"]
    App --> Engine
    App --> Output["lintpile-output"]
    Engine --> VCS["lintpile-vcs"]
    Engine --> Telemetry["lintpile-telemetry"]
    Engine --> Contract["lintpile-core contracts"]
    Packs["files · smells · arch · unreal"] -->|implement Linter| Contract
    Packs -->|optional syntax evidence| Syntax[lintpile-syntax]
    Syntax --> Contract
    Packs -->|provider lookup| Resolution[lintpile-resolution]
    Resolution --> Contract
    CLI -->|umbrella| Stock["lintpile"]
    Stock --> Runner
    Stock -->|register packs| Packs
    CLI -->|standalone| Packs
```

[Syntax](../crates/lintpile-syntax/src/lib.rs) depends on core, never on a pack. It owns the default whole-file grammar adapter, borrowed tree operations and, with its `yaml` feature, reusable matcher definitions. The caller supplies the tree or rule and decides whether to report. The syntax package does not register shipped diagnostics.

Group checks by subject, not implementation language. Engine rules belong in the corresponding engine crate, such as [GameMaker](../crates/lintpile-gamemaker/src/lib.rs). Keep `lintpile-files` for general file hygiene, not engine descriptor validation. [Smells](../crates/lintpile-smells/src) owns cross-language patterns, clone detection and structural checks. [Unreal C++](../crates/lintpile-unreal/src/cpp) owns its Rust checks and its adjacent patterns and fixtures. The patterns form a dependency-free Cargo package so the standalone smells binary can embed them without linking native Unreal analysis. Repository-only policy stays in the CLI.

The `godot` feature selects `lintpile-godot` independently of `yaml`. Use the Godot binary instead of `lintpile-smells` for standalone scene checks. Disable `godot/missing-signal-handler` explicitly if a project previously relied on disabling YAML. The bundled CLI includes both features by default.

Engine adapters can supply generic checks without linking one rule pack to another. [Unity](../crates/lintpile-unity/src/lib.rs) owns the assembly and script readers; architecture checks consume assembly dependencies. [Unreal inputs](../crates/lintpile-unreal/src/inputs/src/lib.rs) owns the localization encoding exception and, with its `build` feature, plugin and module readers and the external dependency directory check. The architecture pack registers that check under its existing ID and shares a single module parse with the graph. A files-only build does not need the C# parser. The runner still owns host discovery and target configuration.

To ask who refers to an assembly without enabling a ban, build one
[`Assemblies`](../crates/lintpile-unity/src/unity_assemblies.rs) per selection
and snapshot. Pass all active paths, including unreadable ones. Compare
`declarations()` with the selected `.asmdef` paths to detect gaps. Iterate
`references()` for the owner path, zero-based ordinal, decoded selector and
local resolution. Match a unique provider by path for incoming references;
keep ambiguous and incomplete answers separate. A missing name here says
nothing about packages outside this selection. The caller supplies membership;
this is not a player compilation graph.

The architecture pack uses the same `UnityAsmdef::occurrences` on each parsed
manifest but checks distinct selectors per owner and joins names only. Thus
a repeated reference is two observations but one direct ban, and GUID lookup
in the library does not change the CLI's name-based graph.

The Cargo package is now `lintpile-smells`. The `yaml` CLI feature, linter key and `[linters.yaml]` settings still select the same checks and project overrides. Built-in origin names are logical pack paths, not checkout paths. `smells/unreal-unimplemented-macro` now originates in `unreal/unimplemented.yaml` and requires an Unreal target. Its category is `smell` and its tags include `unreal`: a single finding can belong to both groups. The category and tags describe the check; `requires` determines where it runs.

### Rule registration

Assemble the selected packs once per project configuration. Resolve YAML layers and allowed replacements in the pack before [`RegisteredPacks`](../crates/lintpile-core/src/rule.rs) checks IDs across owners. Listing, explanations, override checks and fixture audits borrow that catalog, including workspace scope. The engine retains its ordered metadata for reports and provenance. Do not discover rules again from a file's findings: disabled checks are still registered.

Hosts that need the catalog should use [`stock_registry`](../crates/lintpile/src/stock.rs). The vector-only `stock_linters` and slice-based fixture helpers remain available for callers without a shared assembly. `Engine::new` still accepts ad hoc packs; use `Engine::registered` to carry an existing validation through execution.

## Execution

The [product requirements](requirements-review.md) govern coverage, reproducibility, offline operation, data handling and target-specific evidence. A policy pass alone cannot establish completeness. Each linter can declare expected source paths through `Linter::expects_source` so skipped text reads are visible independently of diagnostics.

Lintpile must support workspaces containing at least one million files. With a current snapshot and a complete change list, routine checks should scale with the change and affected dependencies. The [scale acceptance tests](large-workspaces.md#million-file-acceptance-tests) define what must be demonstrated. This remains an unverified requirement.

See [scoped input identity](vcs-inputs.md) for Git index semantics and proposed Perforce changelist support.

1. Load the nearest configuration or explicit override. Resolve parent tables in order and overlay the child. Arrays replace prior values. Reject cycles and unknown configuration fields.
2. Compile embedded YAML, then apply local overrides. Select explicit paths, a VCS scope or the whole root. For [Git staged checks](vcs-inputs.md#git), resolve project policy, rules and graph inputs from the proposed snapshot by default. Explicit configuration can select working-tree policy. Analysis and rendering share temporary copies of selected blobs. Reject unmerged entries and unsupported selected modes.
3. Analyze files in parallel using a [file context](../crates/lintpile-core/src/rule.rs). File caching includes configuration, enabled linter keys, [executable bytes](incremental-analysis.md#native-analysis-identity), source content and selected filesystem metadata. Relative cache directories resolve from the project root. Exclude the current cache file from analysis. A scoped run keeps unrelated entries. Staged checks and fixes bypass the cache.
4. Apply per-file suppression and severity rules. Checks and fix passes share the same comment parser. Workspace linters receive summaries and a read-only filesystem. In a scoped scan, selected paths and in-scope Git deletions determine which graphs need companions. For working files, those graphs share one filtered root walk, separate from initial file selection. For a materialized submission, they reuse the companion paths selected during extraction. Each graph receives only its own companions. Shared discovery counts toward total time, not individual linter times. When the selection includes a module manifest, the architecture pack also reads unchanged manifests allowed by workspace filters. Keep findings with a selected primary or related path and workspace-wide coupling findings. Context files stay outside file counts, cache updates and fixes. The [identifier checker](customizing-lintpile.md#closed-identifier-catalogs) uses this same manifest mechanism for configured catalogs and consumers. For VCS changes the state-key checker reports affected inventories rather than only touched locations, since a removed writer has no current location.
5. Filter baseline occurrences, order diagnostics, then render human, agent, JSON, GitHub or SARIF output. Severity, confidence, category and shadow mode determine the check exit status.

## Source paths are not host paths

`files/no-absolute-paths` checks text, not the host filesystem. Its [scanner](../crates/lintpile-files/src/absolute_paths/scan.rs) keeps byte offsets in the original UTF-8 source. Use [typed-path](https://github.com/chipsenkbeil/typed-path/tree/93554f5a6a79a5d98c446fff724967f83cd72b91) for Windows components on every host. Do not canonicalize, rewrite separators globally or discard verbatim prefixes. `camino` still represents the workspace files containing those strings.

The Windows policy requires a disk or verbatim disk prefix, a root, and either a user directory or a Program Files component. UNC shares, device namespaces, drive-relative paths and URI tokens are not evidence of that dependency. Quoted paths can include spaces. This is a text heuristic, not a language-specific string decoder or shell parser: doubled separators and escaped verbatim prefixes are supported, but concatenation, arbitrary escapes and argument boundaries can be ambiguous. Keep the source spelling in diagnostics and check nearby non-path examples when changing the scanner.

## Autofix previews and writes

Both modes run the same suppression, baseline, edit selection and syntax checks on every pass. A malformed group fails the file. If two valid groups overlap, the later group waits for reanalysis. Only a fixed point qualifies for a patch or a write. The engine compares the original bytes with the final bytes for previews. Intermediate versions stay out of the report.

The CLI uses `Engine::run_with_fix_report` to retain successful files and structured refusals together. `Engine::run` turns refusals into errors for existing callers. Previews skip checkout and replacement, so a successful preview cannot guarantee write permission. For writes, the engine syncs a temporary file beside the target, asks the VCS to prepare the target, copies permissions and checks the source fingerprint again before replacement. A concurrent change between the last check and the rename can still race with the write.

## Project discovery

The configuration directory is the project root. Without configuration use the current directory. Run `lintpile context` there to audit the decision. Host OS and architecture describe the running binary. A Windows host can still target Linux. Host detection never changes checkout line endings or narrows target platforms.

- VCS selection follows CLI override, workspace setting, then the closest marker walking upward. At equal depth Lore wins over Git, then Perforce. Git worktree files count. Perforce accepts a [P4CONFIG filename](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/P4CONFIG.html), `.p4config` or `p4config.txt`. A nonempty `P4CLIENT` is the last fallback before filesystem mode. Discovery works offline.
- A single root [Unreal descriptor](https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/Projects/FProjectDescriptor) supplies a numeric engine association and top-level target platforms. An empty association permits the source engine's `Engine/Build/Build.version` up to a Git or conventional Perforce root. Plugin allowlists do not define the game's platform list. An empty list means no explicit project list. Multiple descriptors, custom associations and unreadable files produce context warnings.
- Unity rule gates compare the numeric release for both `m_EditorVersion` in `ProjectSettings/ProjectVersion.txt` and explicit `[targets]` values. Use one to three decimal components or a full editor version such as `2022.3.5f1`. A channel (`a`, `b`, `f` or `p`) must follow the patch number and have a decimal revision. All `m_EditorVersion` lines must yield the same numeric release. The companion `m_EditorVersionWithRevision` key does not participate. Unsupported versions do not activate Unity-gated rules. An explicit value still takes precedence over detection.
- Godot uses the numeric first entry of the single-line `PackedStringArray` at `application/config/features` in `project.godot` (normally `config/features` under `[application]`). Sectionless files also support the `config/features` shorthand. Other sections cannot supply the target. This describes the project's compatibility declaration. Format version alone is insufficient.
- Descriptor reads are limited to 1 MiB each. Only missing targets are inferred. Explicit `[targets]` keys ignore ASCII case. Later parents override earlier ones and the child wins, including its spelling. For example, `unreal = "5.5"` overrides inherited `Unreal = "4.27"`. Within one file, declare only one spelling per target. Set `detect_targets = false` under `[workspace]` to rely on configured targets. Corpus scans infer each target separately while retaining repository policy. Git staged checks discover project descriptors from the proposed snapshot unless an explicit configuration selects external policy.

## Boundaries

See [architecture checks for game projects](architecture-checks.md) for measured limitations, proposed policies and release evidence.

[Core](../crates/lintpile-core/src/lib.rs) depends only on the [byte probes](../crates/lintpile-formats/src/lib.rs) within Lintpile. The probes have no host, parser or pack dependencies. Native pack code reads only the supplied contexts. The [rule source reader](../crates/lintpile-core/src/rule_sources.rs) selects and reads local YAML at construction, sorting files within each configured layer. The compiler owns parsing and overrides. The repository checks all native packs for `std::fs`, environment variable reads (`std::env::var`, `var_os`, `vars`, `vars_os`) and `std::process::Command`. These can introduce inputs that the cache cannot see. This checks written paths, not aliases resolved across statements. The [engine](../crates/lintpile-engine/src/lib.rs) owns file writes. An optional standalone binary may depend on the app. Check new edges in [workspace policy](../lintpile.toml) and inspect optional, renamed and target-specific dependencies manually.

The [workspace policy](../lintpile.toml) forbids direct dependencies among the native rule packs. The existing `lintpile-smells` dependency on the `lintpile-unreal-patterns` data package supplies YAML rules, not a shared utility layer. Don't extend this exception to share analysis. A helper used by several YAML rules can stay private to their runner. If another pack needs it, extract the common operation without pulling in rule registration or optional parsers for unrelated packs.

Fixes are validated per file. See [quality standards](quality-standards.md) for the write contract and [decisions](decisions.md) for design rationale.

## Capability inventory

Search by symptom before designing infrastructure for a [new failure mode](failure-catalog.md). For example, if reversing two file summaries changes a finding, try the problem first, then trace the operation to callers and tests:

```sh
git grep -in -e '^| ' --and -e 'order-dependent' --and -e 'summaries' -- docs/architecture.md
git grep -n -e 'SnapshotFiles::new' -e 'snapshot_keys_preserve' -- crates
```

The [Unity reader](../crates/lintpile-unity/src/unity_assemblies.rs) indexes paths. The [Unreal registration reader](../crates/lintpile-unreal/src/uasset/registrations.rs) selects only the export and candidate packages. Both need a unique summary. That lookup cannot decide whether two declarations in **different** files conflict. For that, start with [provider resolution](#resolve-a-reference), not another path map.

Check the closest caller against a case that should behave differently. If the operation already fits, adopt it and test the caller. If only the failure is shared, reuse the counterexample. A pack-private example is not permission to depend on its pack. If a phrase misses, use `--and` as above to match terms anywhere in the same row. Check more than the first hit: `import` and `observations` can refer to missing data as well as reuse. If none fit, search [prior work](research-workflow.md#start-with-a-question) by the failed behavior.

| Need | Start here | Reuse boundary and check |
| --- | --- | --- |
| File bytes, metadata, text or diagnostic coordinates | [`FileContext`, `location`, `snippet`](../crates/lintpile-core/src/rule.rs) | Use `ctx.location(span)` for primary and related locations in the same file. Use [`Span::from(range)`](../crates/lintpile-core/src/diagnostic.rs) for a file-relative byte range. Coordinates come from its start. Test multibyte prefixes and unavailable text rather than assuming UTF-8 |
| Exact locations inside derived text | [Copied UTF-8 segments](rule-authoring.md#project-derived-text) | The reader supplies origins. A stripped indent changes the offset; a decoded entity need not have a byte-for-byte origin |
| Byte-preserving delivery | [`payload::compare`](../crates/lintpile-formats/src/payload.rs) and [release adapters](game-analysis.md#verify-byte-preserving-deliveries) | Match complete SHA-256 and length evidence by exact path within one approved target and revision. Keep missing, unknown and mismatched entries separate. |
| Format or grammar for a selected file | [`FileContext::format_hint` and `EncodingHint::for_undecoded`](../crates/lintpile-core/src/file_id.rs), [`language::detect_ast_lang`](../crates/lintpile-syntax/src/language.rs) | Ask only for [the evidence needed](rule-authoring.md#identify-a-file). Never open the path or select a parser just from a tag. |
| Does an edit target numerical data? | [`file_id::ByteRoles`](../crates/lintpile-core/src/file_id/assets.rs) and `FileContext::has_raw_pixels()` | Combine local P6 evidence with glTF buffer declarations from this snapshot. Keep workspace decisions out of the file cache and reapply before reporting and batch planning. |
| Binary prefix and extent | [Format evidence](rule-authoring.md#inspect-an-asset-prefix) | `lintpile-formats` takes supplied bytes and optional whole-object length. Keep filename, role, import stage and validation policy with the caller. |
| Reject duplicate keys in a typed JSON map | [`lintpile_core::json::unique_map`](../crates/lintpile-core/src/json.rs) | Use `deserialize_with` on the map field, before conversion to `Value`. [Baseline counts](../crates/lintpile-core/src/baseline.rs) and [Gameplay Cue routes](../crates/lintpile-unreal/src/cues.rs) reject even equal values under equivalent key spellings. |
| JSON field presence and repetition: duplicate keys | [`lintpile_core::json::Object`](../crates/lintpile-core/src/json.rs) | Parse bounded input once. Compare decoded, case-sensitive root keys. Match `Member::Absent` before applying defaults. Only the consumer knows the expected type or alternate evidence. Child objects use ordinary JSON values, not uniqueness evidence. |
| Order-dependent workspace summaries: duplicate paths or last write wins | Choose the key for [`SnapshotFiles::new`](../crates/lintpile-core/src/rule.rs) before reading. | Reverse the summaries and test `a/b` against `a/./b`: path keys and exact strings differ. A unique path does not prove the file is readable. |
| Literal matches, lines and nested byte ranges | [`SourceSlice`](rule-authoring.md#match-text-without-counting-bytes-between-lines) | Start with the complete file. Test repeated matches and multibyte prefixes. Only unchanged source slices retain exact spans |
| What can the path tell a rule? | [`file_id`](../crates/lintpile-core/src/file_id.rs): `SourceSuffix::from_path`, `ConfigSuffix::from_extension`, `has_text_name`, `is_cpp_extension`, `is_powershell_extension` | Use a final suffix for a language candidate and an exact basename for a named text expectation. Neither selects a parser or proves the bytes are text. Keep case-sensitive manifests and engine roles separate. See [classification boundaries](dogfood-research.md#file-classification-lessons-from-identify). |
| Is this file Markdown? | [`FileContext::is_markdown`](../crates/lintpile-core/src/rule.rs) or [`fs::is_markdown_extension`](../crates/lintpile-core/src/fs.rs) for a bare extension | Match `.md` and `.markdown` ignoring ASCII case. A Markdown hard break, an example path and a large document need the same fact but different decisions. Do not infer a format from a `docs` directory or use a file extension to classify strings in source. |
| Scope and source eligibility | [`PathFilter` and `ReadOnlyFs`](../crates/lintpile-core/src/fs.rs), [`Linter::file_input`](../crates/lintpile-core/src/rule.rs) | Declare the minimum input for a path under the active policy: metadata, bytes or UTF-8 text. The default maps `expects_source` to text or metadata. Reuse the reader's eligibility predicate. Check the pack alone and with a second consumer |
| Required observations: missing input or verified empty result? | [WorkspaceAnalysis::require](../crates/lintpile-core/src/input_gaps.rs), [package imports](../crates/lintpile-unreal/src/uasset.rs), [clone sources](../crates/lintpile-smells/src/clones.rs) | After selecting an applicable consumer, pass a workspace-relative path, stable versioned reason and `Option<T>`. Use the returned value. `Some(empty)` is evidence; `None` marks the analysis partial and samples the reason without dropping independent findings. Initialize other fields with `..WorkspaceAnalysis::default()`. |
| Partial workspace results | `Linter::analyze_workspace`, [architecture inventory](../crates/lintpile-arch/src/lib.rs) | Return proven diagnostics with `Inventory::Partial` when required facts are unavailable. If overriding change projection, use `analyze_workspace_changes` too. Legacy diagnostics-only hooks cannot signal partial results. Test [skip, restore and repair](../crates/lintpile-cli/tests/regression/required_inputs.rs) |
| File syntax shared across checks: repeated parsing | [`FileContext::parse` and `FileGrammar`](rule-authoring.md#reuse-a-whole-file-parse) | Share the unchanged tree, not the meaning of its nodes. Keep suppression comments separate from Rust test examples and schema descriptions. |
| Declarative source pattern | [Smells loader and evaluator](../crates/lintpile-smells/src/lib.rs), [pattern packs](rule-authoring.md) | After target, path and trigger filtering, multiple YAML rules share a depth-first walk. [`run_yaml_rules`](../crates/lintpile-smells/src/scan.rs) indexes rules by syntax kind, not nodes by file. Preserve rule order and compare against independent `find_all` walks in `test-rules` |
| Why was one rule quiet? No findings on one file | [Observe an embedded check](rule-authoring.md#observe-one-rule-during-an-embedded-check) | Watch one file and rule in the original scope. YAML reports selection and matching; the engine records policy and suppression counts before baseline filtering. |
| Native structural walk or duplication | [Structural checks](../crates/lintpile-smells/src/structural.rs), [clone matching](../crates/lintpile-smells/src/clones.rs) | Inspect existing traversals before adding another parse. Test deep trees, generated code and scope changes |
| Which C# accessor does this use? | [Target API binding](rule-authoring.md#bind-c-property-contracts) | Resolve parameter types against all visible competitors before consulting version-specific getter or setter facts. |
| Where did this C# array store land? | [Indexed stores](rule-authoring.md#trace-c-array-stores) | Supply verified array and element contracts. Follow fresh getters, local aliases and explicit setters to separate discarded stores from shared edits. |
| Repeated C# operands | [Read evidence](rule-authoring.md#compare-c-operands) | Compare the dictionary receiver separately from the key. Even a by-value parameter can be implicitly converted twice with different results. |
| Which member does this C++ lvalue select? | [Member lookup](rule-authoring.md#bind-a-c-member-call) | Use `resolve_sites` for named parameters and simple `auto` chains, or supply a known lvalue type and access. Trace hiding and direct base `using` declarations before ranking the receiver and arguments together. |
| Which C++ helper body does this call select? | [Qualified calls](rule-authoring.md#bind-a-qualified-c-call) | Rank the overloads visible here before looking for the selected signature in the active target. A definition in another file need not be visible to the caller. |
| Which C++ cleanups run on this return? | [C++ scope exits](rule-authoring.md#c-scope-exits) | Supply immutable choices and lifetime contracts. Follow each evaluated condition and distinguish captured results from state after destruction. |
| Guarded C++ calls | [Receiver and initializer facts](rule-authoring.md#guarded-c-calls) | Compare declaration and storage spans in the same source. A reference to a copy still names the copy. Supply the contract for the actual effect. |
| How many components must change together? | [Release transitions](rule-authoring.md#find-a-safe-release-route) | Find a route minimizing the largest visible batch and explain why narrower steps fail. |
| Reuse Unreal header imports | [Package observations](../crates/lintpile-core/src/package.rs) and [cache lifetime](incremental-analysis.md#reuse-unreal-header-imports-between-checks) | The engine attaches one scan handle before selected bytes arrive. The Unreal pass also uses it for bounded companion reads. Resolve imports in the current workspace. |
| Inspect configured script calls | [Script projection](../crates/lintpile-syntax/src/script.rs) and [cache lifetime](incremental-analysis.md#reuse-python-calls-between-checks) | Supply an ordered vocabulary and exact source. Share `WorkspaceContext::script_calls` across views of one scan. Hosts constructing a context initialize it with `lintpile_core::script::ScriptCalls::default()`. |
| Share facts across native rules | [Local providers](rule-authoring.md#share-typed-analysis-providers) | Request only the projections a rule needs. Cache values and gaps together for one analysis, never across snapshots. |
| Compose native rule conditions | [Lazy checks](rule-authoring.md#compose-native-conditions) | Combine independent checks or pass proven evidence to a dependent check. Only a final undecided result marks the rule inventory partial. |
| Can indistinguishable cases share a response? | [Common actions](rule-authoring.md#choose-before-the-cases-are-distinguishable) | Get every shared choice or a source-backed conflict. Pairwise overlap is insufficient. |
| Can simultaneous demands use distinct positions? | [Exclusive assignments](rule-authoring.md#assign-exclusive-positions) | Resolve one fixed profile. Return a pairing, an undersupplied group with every neighboring slot, or uncertainty. Not a check of aggregate capacity. |
| Does one record satisfy the entire rule? | [Scoped records](rule-authoring.md#check-records-in-one-scope) | Evaluate one predicate per unambiguous ID. Ask for any, all or exactly one match without pooling evidence across releases or attempts. |
| Which facts follow from several prerequisites? | [Grounded derivations](rule-authoring.md#grounded-derivations) | Combine positive facts within one configuration. Replay a proof from its seeds, even through cycles. |
| Which legal cases activate this branch? | [Finite conditions](rule-authoring.md#finite-conditions) | Keep every matching row and a stable witness. Prove inactivity only over a nonempty, closed scope. |
| Coverage across cases | [Alternatives and first-use attribution](rule-authoring.md#coverage-across-legal-cases) | Compare one requirement across supplied cases. Distinguish a shared cache slot from the output credited with its read. Keep a proven gap, a contrasting success and uncertainty separate. |
| Can a fixed observation support a decision? | [Check a projection](rule-authoring.md#check-a-projection) | Compare required answers within each group of identical reader inputs. Keep a counterexample even if other cases are missing. |
| Which saved facts preserve future behavior? | [Distinguish checkpoints](rule-authoring.md#distinguish-checkpoints) | Find a shared input sequence that exposes a difference and enumerate minimal field combinations. |
| Which operations run on one selected path? | [Selected statements](rule-authoring.md#follow-one-selected-statement-path) | Classify effects on a validated block. Keep the prefix at unknown operations. Python and Rust stdout checks share this traversal. |
| Ordered events per identity | [Protocol rules](rule-authoring.md#ordered-events-per-identity) | Feed a known linear history to `protocol::Rule`. Keep interleaved keys independent, retain evidence and invalidate uncertain histories. No inference of runtime order from source text. |
| Validate host destinations against selected inputs | [`check_with_preflight`](../crates/lintpile-runner/src/lib.rs), [`SelectedInputs`](../crates/lintpile-engine/src/scope.rs) | The CLI checks artifact identity after workspace analysis but before cache publication or edits. Borrow selected working paths, graph companions and ignore policy paths recorded by the original directory walks, not diagnostic paths or a second walk. Git staged checks use the snapshot including companions and deletions. For VCS scopes, ask [`VcsProvider::index_paths`](../crates/lintpile-vcs/src/lib.rs) and [`reference_paths_for`](../crates/lintpile-vcs/src/references.rs) for index files and current revision storage rather than assuming a checkout layout. The runner maps target evidence from the policy snapshot to working paths in `Prepared::target_files`. Packs expose loaded policy paths through [`Linter::policy_files`](../crates/lintpile-core/src/rule.rs) so hosts can protect working files without reloading the pack or parsing display names. |
| Git attributes | [`Submission::prepare_graphs`](../crates/lintpile-vcs/src/submission.rs) and [`PreparedSnapshot::git_attribute_files`](../crates/lintpile-vcs/src/submission/attributes.rs) | Share versioned attribute queries and selected raw blobs by ID. Keep text conversion (16-byte prefix) and named filter comparison (complete sub-KiB blobs) independent per path. Query Git for unmatched IDs. |
| Scope independent inventories within a pack | [`Linter::scope_workspace`](../crates/lintpile-core/src/rule.rs) | [State keys and identifiers](../crates/lintpile-smells/src/literal_ids.rs) select directly touched namespaces before copying proposed companions or walking working files. Use the same subset for analysis. |
| Carry file facts into a workspace check | [`Linter::workspace_pass` and `WorkspacePass`](../crates/lintpile-core/src/rule.rs) | [Unreal package checks](../crates/lintpile-unreal/src/uasset.rs) keep imports, redirector evidence or a parse error, not the package or name table. The [scene example](../crates/lintpile-engine/tests/authoring.rs) decodes one selected inventory. An unobserved path is not an empty file. |
| Cross-file lookup | [`WorkspaceContext::manifest_files`](../crates/lintpile-core/src/rule.rs) indexes a pack’s manifests with `SnapshotFiles`. `keys` and `contains_key` include ambiguous inputs; `file` and `text` require a unique non-link summary. | Read the supplied snapshot, not disk. Test conflicting working copies and unchanged neighbors with [`MemoryReadOnlyFs`](../crates/lintpile-core/src/fs.rs). Check both summary orders with [`with_duplicate_summaries`](../crates/lintpile-test-support/src/lib.rs). |
| Which declaration does an imported name denote? | [Scoped symbols](rule-authoring.md#follow-imports-to-a-declaration) | Resolve the nearest visible introduction, then follow exact export names through re-exports. Supply module identities and visibility layers, not a global collection of matching spellings. |
| Can the reader discover a shipped asset? | [Reader traces](#trace-an-asset-lookup) | Compare listings, existence guards and ordered lookups by provider identity, not file count. |
| Resolve a reference | [Shared provider index](#resolve-a-reference) | Given the active providers and their inspection results, find declarations or explain why the answer is uncertain. Only for additive inventories with one expected provider per key |
| Can all integer bounds hold together? | [Difference constraints](rule-authoring.md#check-integer-bounds-together) | Supply one resolved set of required inequalities. Get a feasible assignment or the declarations on a contradictory cycle. |
| Did a slot update or a shared item edit reach the owner? | [Copies and writeback](rule-authoring.md#copies-and-writeback) | Supply resolved access and transfer facts. Separate the write destination from what a later read sees, including stale replacement versus additive union. |
| Which writes through helpers survive in caller storage? | [Ordered helper effects](rule-authoring.md#ordered-helper-effects) | Apply resolved summaries on one path. Keep copies private, preserve repeated actuals and distinguish a cached use from the physical read. |
| What state and handles survive cleanup? | [Correlated paths to effective exits](rule-authoring.md#correlated-paths-to-effective-exits) | Supply immutable choices and cleanup edges. Separate a pending return from delivered ownership and compare surviving values with entry. |
| Value at a use or argument forwarded by a helper | [Values and positional projections](rule-authoring.md#follow-a-value-through-assignments-and-helpers) | Supply resolved bindings and evaluation order. Separate a value snapshot from a storage alias. Keep uncertain writes and unsupported calls unknown. |
| What does this Rust child inherit? | [Command site](rule-authoring.md#inspect-one-rust-child-command) | Read direct builder arguments, directory and per-key environment changes from the existing tree. No shell interpretation or host reads. |
| Can this Rust callback reach a helper? | [Written call chains](rule-authoring.md#trace-a-rust-call-chain) | Start at a unique body and retain the callee range for each hop. A written path need not execute. |
| Which Rust branches reach a statement? | [`rust_flow::before`](../crates/lintpile-syntax/src/rust_flow.rs) lowers a block prefix from an existing Rust tree. [CLI write guards](../crates/lintpile-cli/examples/write_guards.rs) supply the effects and query every arrival. | Covers `if` and block `else`, not loops or arbitrary helpers. Reject unclassified effects. A syntactic branch need not be feasible. |
| Must a fact hold at a use or exit? | [Control-flow queries](rule-authoring.md#check-every-arrival-at-a-use-or-exit) | Run `ConditionalGraph::flow_from` on resolved operations. Distinguish a bypass, a guarantee, an unreachable point and missing information. |
| Conditional paths: a dependency appears on the wrong target | [Target-specific witnesses](architecture-checks.md#target-specific-witnesses-for-native-rules) | Use `lintpile_core::graph::ConditionalGraph` on resolved occurrences. Keep source locations, edge kinds and activation per configuration. Unknown is not unreachable. |
| Which operations share facts or disagree? | [Footprints](../crates/lintpile-resolution/src/footprint.rs) group members by selected keys or compare two key sets. [Rust callers](../crates/lintpile-arch/src/rust_methods.rs) use fields and signed guard terms. | A logging field can connect unrelated methods. Inspect the sites and retry without incidental keys before suggesting a split. |
| Dependency graphs | [`is_workspace_manifest` and architecture extraction](../crates/lintpile-arch/src/lib.rs), [C# module declarations](../crates/lintpile-unreal/src/inputs/src/build_cs.rs) | Reuse the approach, not an assumed shared graph. Verify edge direction and unresolved names before cycle detection |
| Engine formats | [INI reader](../crates/unreal-ini/README.md), [INI rules](../crates/lintpile-unreal/src/ini.rs), [BuildGraph](../crates/lintpile-unreal/src/buildgraph.rs), [package reader](../crates/lintpile-unreal/src/uasset.rs) | Extend the owning reader. Keep version, activation and partial-read limits visible |
| One native check or several over shared input: disabled rules still request work | [`Rule<I>` and `RuleContext`](rule-authoring.md#native-rules-over-typed-inputs) | Bind the catalog and findings once. `Rule::evaluate_all` requests evidence once for the active group, not once per ID. When all consumers are off, [skip the read](../crates/lintpile-engine/tests/authoring.rs). Packs still own path selection and scheduling. |
| Rule identity, confidence and suggestions | [`RuleMetadata` and `Linter`](../crates/lintpile-core/src/rule.rs), [diagnostics](../crates/lintpile-core/src/diagnostic.rs) | Keep stable IDs. Distinguish a human hint from an executable edit. Verify report and suppression behavior |
| Can unchanged packages stay warm when the cycle changes? | [Reuse Unreal import observations](incremental-analysis.md#reuse-unreal-header-imports-between-checks) from the `WorkspacePass`, not [cycle membership](../crates/lintpile-cli/tests/regression/scoped_comparison/packages.rs). | Compare the full group and fingerprint after changing one neighbor. A file cache hit alone does not establish import reuse. |
| Caching and comparable scans | `Linter::cache_key`, [cache](../crates/lintpile-engine/src/cache.rs), [provenance](../crates/lintpile-engine/src/provenance.rs) | Do not persist new analysis state in a pack. Change policy and dependency bytes independently and compare with an uncached scan |
| Edits and file replacement | [`accepts_rewrite` contract](../crates/lintpile-core/src/rule.rs), [planning](../crates/lintpile-engine/src/autofix.rs), [writes](../crates/lintpile-engine/src/fix_files.rs) | Emit edits only. The engine handles grouping, convergence and replacement. Test [fix safety](quality-standards.md#autofix-techniques) |
| Per-match fix tests | [`lintpile_test_support::assert_proposals`](../crates/lintpile-test-support/src/proposals.rs) (dev-dependency only) | Compare raw proposals by path, rule and diagnostic byte range before policy or planning. |
| Native workspace tests | [`lintpile_test_support::workspace`](../crates/lintpile-test-support/src/lib.rs) (dev-dependency only) | Supply relative paths and bytes. For stale snapshots, change a summary after construction without changing the stored bytes. |
| Rule and fixture review | [Audit](../crates/lintpile-smells/src/audit.rs), [fixture runner](../crates/lintpile-engine/src/rule_tests.rs) | Inline fixtures exercise file rules. Use workspace tests for joins and CLI tests for selection or writes |

If the needed fact is absent, demonstrate it with a small pack-local experiment. A second independent consumer and compatible identity, freshness and coverage requirements are reasons to [revisit the shared interface](decisions.md#evidence-for-widening-the-interface), not reasons to couple two rule crates directly.

### Trace an asset lookup

A resource can remain loadable by key but disappear from a filtered directory listing. Run `mise exec -- cargo run --locked -p lintpile-resolution --example readers` for [Godot and Unity examples](../crates/lintpile-resolution/examples/readers.rs). These use restricted source fragments and explicit target assumptions, not engine execution or general parsers.

1. For one target and snapshot, project each provider separately for each access method. Keep a stable identity across views, logical key, actual spelling, availability and contributing sites. Retain hidden alternatives. Supply `Unknown` for uncertain access, `Inventory::Partial` for gaps such as unknown providers or names. Don't assume an uninspected mount is empty.
2. Replay the consumer with [`discovery::Reader`](../crates/lintpile-resolution/src/discovery.rs). Filter projected names with `list`; it returns an unordered set, not a filesystem iteration order. Branch on `exists` only when known. Use `first` for ordered alternatives that advance on definite misses. Multiple identities at one tier conflict. The adapter owns path and case rules, target guards and any other fallback conditions.
3. Compare final identities against the requirement. Use `first_difference` to index the traces and inspect `steps` for the call and contributing rows. An earlier miss can be harmless, two incomplete traces don't prove equivalence, and a predicted selection doesn't prove load success. Track the directory inventory and settings as dependencies even for an empty listing. Rebuild both views after membership, producer or configuration edits, even for unchanged readers.

Bound inputs before replay: each step scans the supplied slice and keeps references to relevant rows. For repeated unique-key lookups without ordering or per-method visibility, prefer the provider index below.

### Resolve a reference

A task named `Cook` has no visible registration. Was its provider removed from the target, or did the reader skip it? An index built from visible files alone can't tell.

1. For one snapshot, target and namespace, get the active provider IDs independently of the records you could read. If membership is unknown, don't assume an empty target. Choose IDs at the unit that must be unique, such as a script sidecar or a task registration, not a whole assembly containing several registrations.
2. Build [`ProviderIndex::for_target`](../crates/lintpile-resolution/src/resolution.rs) once. Supply declarations with original locations. An inspected provider with no definitions returns `Some(vec![])`; unavailable evidence returns `None`. Rebuild when membership, records or coverage change.
3. Keep the use location. The [script](../crates/lintpile-unity/src/references.rs) and [task](../crates/lintpile-resolution/src/references.rs) adapters reject unsupported forms before lookup. A single visible provider is unique only with complete coverage. Two distinct providers already prove ambiguity. The caller decides what to report.

The [paired examples](../crates/lintpile-unity/tests/resolution.rs) use supplied records, not an engine import or CLI scan. Don't use this contract for ordered overrides. The [module graph](../crates/lintpile-arch/src/lib.rs) also has explicit path edges and the [identifier check](../crates/lintpile-smells/src/identifiers.rs) rejects an invalid catalog as a whole. Keep those policies separate.

For new rules use `lintpile-resolution` for generic lookup and XML tasks. Unity GUIDs, `unity_script`, `unity_scripts` and `unity_assemblies` moved to `lintpile-unity`. The architecture pack re-exports the existing `references` and `resolution` modules for compatibility. No pack is required for either adapter.

#### Unity player scripts

After successful compilation, export the active build target and flatten every assembly's `sourceFiles` from [CompilationPipeline.GetAssemblies](https://docs.unity3d.com/6000.0/Documentation/ScriptReference/Compilation.CompilationPipeline.GetAssemblies.html) with `AssembliesType.PlayerWithoutTestAssemblies`. Use canonical project-relative paths with forward slashes. Don't filter packages, switch targets or reuse an export from another revision. Only the producer can attest that the list is complete.

```json
{"target":"StandaloneWindows64","selection":"PlayerWithoutTestAssemblies","complete":true,"sourceFiles":["Assets/Player.cs"]}
```

Pass that JSON to [`PlayerScripts::from_export`](../crates/lintpile-unity/src/unity_scripts.rs). A partial export, unsupported target, package or malformed path prevents lookup for the entire target. On success, call `scripts.index(workspace, config)` once and pass the index and each prefab's extracted `fileID`, GUID and type to `references::unity_script`. Keep the prefab's use location separately. A scoped query needs the same provider coverage as a full query.

A move with the sidecar preserves the GUID. A new GUID can leave the old one missing. An omitted active sidecar instead leaves inspection incomplete. The [snapshot tests](../crates/lintpile-unity/tests/unity_scripts.rs) exercise these distinctions. Only the script summary and bounded version-2 metadata header are needed, not C# contents or a full importer parse. This is evidence of a declaration in one compilation, not a verdict on asset validity, runtime loadability or all Unity dependencies.

### Compare responsibilities and guard conditions

Use `rust_methods::Methods::collect` with a Rust `impl_item` and the source it came from. [These examples](../crates/lintpile-arch/tests/rust_methods.rs) contrast equally sized implementations. No CLI finding or threshold changes.

- `groups` connects direct functions transitively by written `self.field` uses. In the field-only view, a method with no selected fields stands alone. Inspect `uses(method)` and its `sites()` on a known member to see the field names and byte spans. A call to `self.log()` is not a field use. Select `Member::Method` too to connect calls with like-named declarations and other callers. Count `self.log.write()` against the `log` field. Names are written evidence, not resolved targets. Aliases and other impl blocks can still connect apparently separate groups. A macro invocation in a body makes field coverage partial and withholds the partition.
- `compare` takes two names the caller expects to enforce the same policy. For a single `bool` tail expression made of `self.field`, zero-argument `self.field.test()` calls, negation of these atoms and `&&`, it returns the terms present on just one side, including their original sites. For a before/after comparison call `difference` on the two `guard` footprints. Reordering does not change the set, but a call could have side effects. Unsupported bodies such as disjunctions give no answer. This does not prove behavioral equivalence, identify which side is correct or decide whether sharing code is desirable.

For another language, build one `Footprint` per operation, recording each stable key and site. Distinguish operations with zero uses from unknown coverage. Use `groups` with a complete member inventory for a partition or `difference` on two complete footprints without scanning all pairs. Keep targets and scopes separate.

### Resolve Unity assembly selectors

Build one [`Assemblies`](../crates/lintpile-unity/src/unity_assemblies.rs) per project, target and snapshot. Pass `Assemblies::new` the complete set of active `.asmdef` and `.asmref` paths, even those unavailable to the reader. Never combine inventories from independent games or assume a filtered checkout is complete. Rebuild after a sidecar-only change too.

- `dependencies(path)` returns one result per `.asmdef` reference. Keep the path and array index as the use site. For a unique match, `name(hit.provider)` gives the declared assembly name even after a GUID-preserving rename.
- `owner(path)` resolves the `.asmref` selector for that folder. This is not a dependency edge. Both calls return `None` for an inactive or unreadable input, not an empty dependency list.

The [paired tests](../crates/lintpile-unity/tests/unity_assemblies.rs) show why exact names and `GUID:` references need separate coverage. A missing version-2 sidecar leaves GUID lookup incomplete but need not obscure a name. This library operation does not select packages, evaluate platform constraints, walk child folders or change CLI graph checks.

### Compose and test a local fact

A helper can earn its place with one rule if it makes a tricky question easy to test. Keep rule-specific helpers private. Put reusable syntax operations in `lintpile-syntax` so other packs can call them without importing the rule. Return evidence from the supplied input, not a severity or a decision to report. For example:

| Question | Combine these pieces | Counterexample |
| --- | --- | --- |
| Which operands does this guard compare? | [Dispatch](../crates/lintpile-smells/src/structural/dispatch.rs): `unwrapped` → `binary` → `collect` | `a == b == c` isn't a single binary comparison. Four alternatives in one guard aren't four branches. |
| What did this script pass to a configured API? | [Script calls](../crates/lintpile-syntax/src/script.rs): `ScriptCall::from_node` pairs the call and callee → `matches_api` → `string_argument(0)` | `press(key, 'jump')` supplies no plain first string. Never search later arguments for one. |
| Which value supplies a Python parameter? | [Call binding](../crates/lintpile-syntax/src/python_calls.rs): build `Signature::from_function` once for a known free function, then `bind` each `ScriptCall`. [Two callers](../crates/lintpile-syntax/examples/python_calls.rs) check incompatible calls and omitted options. | An explicit `False` is not an omission. Decorators, variadics and unpacking are unsupported, not evidence of a mismatch. |
| Which nearby Rust `let` supplies this name? | On the containing statement, pass `NAME: {pattern: $ARG}` and a `DECLARATION` matcher to [`lintpile-rust-local`](../crates/lintpile-syntax/src/utilities/rust-local.yaml.inc). See [expression splitting](../crates/lintpile-cli/rules/project/expression-split.yaml) and [Git fixtures](../crates/lintpile-cli/rules/project/git-fixture-env.yaml). | Same-block syntax only. Skips comments and bare `f();` calls, not assignments, macros or other declarations. No proof of call purity, type or binding inside nested scopes. |
| Which Python declaration is visible at this use? | [Python bindings](../crates/lintpile-syntax/src/python_bindings.rs): collect once from the module, then call `lookup` on the identifier node in that tree. | In `[stop() for stop in (stop(),)]`, only the second call sees an outer import. Neither spelling nor the nearest enclosing comprehension is enough. |
| Where is the mutation inside an Unreal assertion? | [C++ checks](../crates/lintpile-unreal/src/cpp/mod.rs): `argument` → `mutation` → `assertion` diagnostic | Constructing a lambda can evaluate its captures without executing its body. Don't walk every descendant. |
| Which names could explain a typo? | [CLI suggestions](../crates/lintpile-app/src/suggestion.rs) use `strsim` for Damerau–Levenshtein distance. [Game ID candidates](../crates/lintpile-smells/src/literal_ids.rs) probe bounded letter edits in both directions and keep ties. See the [text library review](text-library-review.md). | A near match isn't an identity. Don't silently resolve `chapter_01` to `chapter_02` or select the first of two equally plausible keys. |
| How can a project rule reuse Tick scope? | Pass a local callee matcher to the [embedded C++ utility](customizing-lintpile.md#reuse-unreal-tick-call-matching), as the [loader rule](../crates/lintpile-unreal/src/cpp/patterns/unreal-cpp.yaml) does. | `Other::StaticLoadObject` isn't a global call. The shared matcher handles qualification and scope, not symbol resolution. |

For the script example, test the helper on a parsed call before testing a rule. In `press('jump')`, the token occupies bytes `[6, 12)` and its content `[7, 11)`. `press()` returns `Absent`; an expression or escaped string returns `Other`. The [unit test](../crates/lintpile-syntax/src/script.rs) checks both ranges after comments, multibyte text and CRLF in Python and JavaScript.

Then verify the consumers independently. [Identifier references](../crates/lintpile-cli/tests/regression/identifiers.rs) highlight the quoted token in a top-level call. [State keys](../crates/lintpile-cli/tests/regression/state_keys.rs) highlight just the content and abstain from inferring a missing writer if a configured writer uses a dynamic key. The borrowed call view retains no syntax tree after the scan. Neither scope nor completeness belongs in the argument helper.

### Resolve a Python use

Run `mise exec -- cargo run --locked -p lintpile-syntax --example python_calls` to compare `select(child, editor=True)` with a legal call that defaults `include_editor`. Bind only after establishing the target and validating the surrounding syntax. `None` means unknown, `Some(Err(...))` identifies a conflict and `Some(Ok(...))` maps normalized parameter names to expression spans. Read `Explicit` in the call source and `Default` in the declaration source. The mapping does not evaluate expressions or infer whether an omission was intentional.

Use `Bindings::collect(&tree.root())` on the existing Python parse. Given a call, pass its bare callee or the base identifier from `ScriptCall::api_root` to `lookup`. The use and returned declaration nodes carry half-open byte ranges. A simple parameter, loop target, assignment or import is a declaration, not proof of the object's value. Only `NotFound` reached the module without a declaration. A failed collection or `Unknown` is not a builtin.

The lookup checks each enclosing region. A comprehension's first iterable evaluates outside that region, but its body, filters and later iterables do not. This matches [Python's expression rules](https://docs.python.org/3.12/reference/expressions.html#displays-for-lists-sets-and-dictionaries) and [Ruff's visitor order](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/crates/ruff_linter/src/checkers/ast/mod.rs#L2571-L2627). A [walrus](https://peps.python.org/pep-0572/#scope-of-the-target) can affect the containing scope even though the loop variable cannot. Conflicts, possible writes and unsupported boundaries such as lambdas block lookup rather than falling through to an outer name.

[Debugger checks](../crates/lintpile-smells/src/python_debugger.rs) decide which imports and preceding assignments can name a hook. [State keys](../crates/lintpile-smells/src/state_keys.rs) keep matching configured spellings and link a reader's local parameter or comprehension target when known. Neither caller walks scopes. Resolving a parameter does not tell either rule which argument reached it.

## Source import boundaries

`[[linters.arch.forbidden_imports]]` defaults to `mode = "literal"`: the
first substring per pattern on each non-comment line, including strings and
longer names. Use `mode = "rust-path"` for Rust API boundaries (see
`lintpile.toml`). Use `::`-separated components such as `std::fs`, without
spaces or wildcards. The mode only applies to `.rs` files under the configured
`files` and `exclude` globs. It matches written prefixes of imports, types and
qualified references, not `std::fsExtra` or `other::std::fs`. In
`use std::{fs, io}` the span is `fs`; `use std::fs::{read, write}` has one
shared forbidden prefix. Extra braces keep the outer prefix: `std::{{fs}}`
counts, `other::{{std::fs}}` does not. A leading `::` adds no component,
including in `use ::{std::fs};`. Independent references on a line report separately.

The matcher also parses selected macro arguments as Rust expressions:

- `matches!`: the first expression, not the pattern or guard. Ambiguous
  top-level commas are unsupported.
- `format!`: positional and named arguments after a literal format string.
  This does not validate placeholders.
- `vec!`: list elements and both expressions in `[value; count]`.

Use bare names or `std::` (also `core::matches!`, `alloc::format!` and
`alloc::vec!`, with or without leading `::`). A same-file macro definition
or import mentioning the name skips that bare form; a wildcard import skips
all bare forms. This conservative check can miss unrelated uses. Nested
macro arguments stay opaque: `format!("{:?}", std::fs::read(p))` exposes
`std::fs`, but `format!("{}", stringify!(std::fs::read(p)))` does not.

Unlike compiler-based Clippy disallowed method/type checks, this policy runs
before compilation and can flag the import itself. It does not resolve renamed
crates, local shadowing or aliases at use sites, expand macros or evaluate
`cfg`. A match is evidence about spelling, not a resolved dependency edge.
