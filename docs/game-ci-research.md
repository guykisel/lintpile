# Finding game build failures before the cook

Research and proposed acceptance tests, 2026-12-23. This is a design note. Engine versions, target settings and studio extensions are inputs to the analysis. Pin them with every reference fixture. The [roadmap](roadmap.md) tracks implementation and [telemetry research](telemetry-research.md) covers measurement.

Further investigation covers [engine build failures and signed artifacts](game-build-preflight.md) and [Unreal cook hooks, class filters and UnrealAssetStringify source](unreal-cook-research.md).

The [CI and toolchain review](ci-toolchains.md) adds UE6 source evidence, XML complexity guidance, CI provider contracts, safe logging, vendored Python and Linux/macOS checks.

## Where to run each check

The first goal is to catch a deterministic error before an expensive job starts. The second is to identify which jobs need more work. A clean lint result alone cannot certify reuse of cooked or compiled output.

| Stage | Inputs and checks | Example action |
|---|---|---|
| Local edit or pending submit | File inventory, bounded headers, syntax, versioned task schema | Show a texture import warning or link a misspelled XML parameter to its C# field |
| CI preflight | Complete proposed snapshot, unchanged dependencies, target matrix, fresh manifests | Check expanded graphs, missing references, path collisions and changes in downstream work |
| Engine validation | AutomationTool, editor validators, UBT and cooker records | Verify a suggested target set and run validators that require loaded assets |
| Scheduled and release checks | Clean reference builds and representative incremental builds | Detect stale reuse, missing edges and nondeterministic outputs |

Epic's [Horde tutorial](https://dev.epicgames.com/documentation/unreal-engine/horde-build-automation-tutorial-for-unreal-engine) describes testing an editor build on a Perforce shelf before submission. Its [Data Validation plugin](https://dev.epicgames.com/documentation/unreal-engine/data-validation-in-unreal-engine) supports command-line CI and custom validators. C++ rules run by default, so record which other validators were enabled. Rare's [Sea of Thieves testing talk](https://media.gdcvault.com/gdc2019/presentations/Masella_Robert_AutomatedTestingOf.pdf) illustrates the separate role of gameplay tests integrated into builds. Keep those tests for behavior that static checks cannot establish.

Give an artist the asset, target, observed value, expected value and next step. Show the earliest failing prerequisite once with affected jobs attached. Track time to first actionable failure and compare with the original failure stage. Estimate saved compute from actual job histories, accounting for parallel work and retries. A 90-minute cook is a motivating example, not a measured saving.

## First cross-language contract — BuildGraph XML and C#

The [current validator](../crates/lintpile-unreal/src/buildgraph.rs) parses one XML document, collects names and tagged outputs, checks literal dependencies and finds cycles. Outside supported macro calls it skips references containing property substitutions. It can count uncertain branches as live or miss producers from includes.

### Inactive node probe

On Windows at `5b9bee1` with Rust 1.100.1, enable the Unreal pack and `check_buildgraph`, set workspace VCS to `none` and run `lintpile check Build.xml --no-cache --format agent` on this fixture.

```xml
<BuildGraph xmlns="http://www.epicgames.com/BuildGraph">
<Agent Name="Build" Type="Win64">
<Node Name="Compile" If="false"/>
<Node Name="Cook" Requires="Compile" If="true"/>
</Agent>
</BuildGraph>
```

Keep line 3 blank when removing Compile. The [element reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/buildgraph-script-elements-reference-for-unreal-engine) says a false condition excludes the node. The expected column applies that rule. These are Lintpile observations only, pending comparison with a pinned Unreal invocation.

| Compile | Cook | Expected missing reference | Observed |
|---|---|---|---|
| true | true | No | Exit 0 |
| Removed | true | Yes | Exit 1 at 4:1 |
| false | true | Yes | Exit 0 |
| Removed | false | No | Exit 1 at 4:1 |

Both exit-1 cases reported `unreal/buildgraph-undefined-ref`. The table records the original behavior. The validator excludes subtrees whose `If` is provably false, including nested tag producers. The third case now reports the missing dependency and the fourth stays quiet.

The [condition reader](../crates/lintpile-unreal/src/buildgraph/condition.rs) handles ASCII Boolean literals, quoted strings, identifiers, `!`, `==`, `!=`, `And`, `Or` and Boolean groups (up to 16 levels of grouping and negation). [Property substitution](../crates/lintpile-unreal/src/buildgraph/activation.rs) uses earlier definite `Property` values with simple names. It expands text **before** parsing: if `Flag` holds `true Or true`, `!$(Flag)` means `!true Or true`, not `!(true Or true)`. A bare `Flag` is a literal, not a lookup. Expansion is limited to 4096 bytes per value and 1 MiB of substituted bytes per document.

An `Agent` and each `Node` body introduce local properties. Assigning an existing name updates its owner; a new name expires with the body unless `CreateInParentScope="true"` places it one scope higher. A `Do` block and selected switch arm share their enclosing scope. A conditional write whose execution is uncertain can invalidate a value but cannot establish a new one.

Each `Switch` considers its direct arms in order. A false `Case` is skipped. A true `Case` or `Default` rules out later arms. For example, with an unknown first guard followed by `true`, either case can run but the default cannot. A write in the first arm cannot influence the second guard because reaching it means the first arm did not run.

[Local macro expansion](../crates/lintpile-unreal/src/buildgraph/activation/macros.rs) registers definitions without counting their contents. An active `Expand` binds caller values to required and optional parameters (omitted optionals are empty). A macro name is not a file tag. Direct nodes, aggregates, simple task `Tag` attributes and nested expansions contribute to the same duplicate, dependency and cycle checks as literal declarations. Findings point to the outer call with related declaration and nested call sites.

Calls are limited to 16 levels, 64 attributes per call, 1 MiB of replayed definition ranges and 2048 generated nodes plus input/output entries per document. Missing arguments, uncertain activation, unsupported bodies (including property writes), extensions or exceeded limits discard that call's contributions. `unreal/buildgraph-incomplete-expansion` identifies the first gap; missing-reference checks are withheld file-wide because even a later unresolved call might provide the missing output. This hint is not an engine error or a workspace inventory flag. Compare with preprocessed engine output before relying on the result.

Outside calls, unknown conditions still participate in the raw graph. Possible writes invalidate known values. The reader does not separate all mutually exclusive paths, load includes, run functions, infer option overrides or unroll loops. A clean result cannot establish coverage for a specific invocation.

### Resolve the graph for one invocation

1. Identify the entry script, engine revision, selected targets, option values, platform, enabled automation assemblies and relevant environment inputs. Resolve includes through the workspace filesystem. Record every contributing file and source span.
2. Index macro definitions separately from executable nodes. Bind each `Expand` to a `Macro`, validate required and optional arguments, then expand with the applicable property scope. Retain the definition, call site and include chain. Test missing, duplicate, recursive and nested invocations, argument shadowing, defaults and repeated calls producing distinct names.
3. Evaluate supported properties, conditions, choices and loops in script order. Bound include depth, expansion count and generated nodes. Mark unresolved branches incomplete. Avoid declaring a missing producer or duplicate across mutually exclusive branches without evidence.
4. Build separate edges for required inputs, produced tags and ordering. [Epic's element reference](https://dev.epicgames.com/documentation/unreal-engine/buildgraph-script-elements-reference-for-unreal-engine) says `After` only orders already-selected nodes. Treating it like `Requires` inflates the affected set. Compare selected nodes, tags, cycles and ordering across configurations.

The [Epic forum report](https://forums.unrealengine.com/t/build-graph-failed-macro-expansion-only-emits-a-warning/2853849) is confirmed by the [5.9 and UE6 readers](ci-toolchains.md#buildgraph-source-review). A missing required argument warns and suppresses expansion. Include a fixture where that drops a validation node even though the remaining graph is valid.

### Support custom tasks without loading studio code locally

[Epic's task reference](https://dev.epicgames.com/documentation/unreal-engine/buildgraph-script-tasks-reference-for-unreal-engine) describes the C# task class, `TaskElement` registration linking the XML name to a parameter type, and `TaskParameter` metadata on fields. [UAT's documented switches](https://dev.epicgames.com/documentation/unreal-engine/how-to-use-buildgraph-for-unreal-engine) provide three complementary inputs.

| Reference artifact | Purpose | Limitation |
|---|---|---|
| Schema generated with `-Schema=<file>` | Accepted names, types and required attributes for loaded tasks | A task absent from a stale or partial schema may still be valid |
| XML from `-Preprocess=<file>` with `-ListOnly` | Compare resolved structure without executing graph nodes | Capture the exact options and validate what the engine revision emits |
| JSON from `-Export=<file>` | Compare build-system graph and selected dependencies | Does not establish what arbitrary C# code reads or writes |

Generate these artifacts in a trusted engine job with studio assemblies loaded. Include engine, plugin and assembly revisions, schema digest, target and options. A local lint run should consume data without compiling or invoking project tasks. Avoid silently substituting a stock engine schema for a studio one.

Extract C# registration, field and public instance property locations for navigation. Start with literal attributes and resolvable type references. For partial classes, aliases, constants, inheritance or conditional compilation, use a compiler-resolved manifest when available. Flag source/schema drift separately. A generated schema describes the loaded build, while edited source may describe the next one.

**Example fixture.** A team registers `BakeAtlas` with required field `SourceDir`. An included macro expands to a call using `InputDir`. Report the attribute at the XML call, link the C# declaration and macro invocation, and identify affected targets. Change only the C# field in a second fixture. Unchanged XML consumers must be rechecked. If the schema predates that change, request regeneration before treating the mismatch as definitive.

Optional studio metadata can describe consumed tags, generated paths, external files and side effects. A parameter named Output is insufficient proof of a produced artifact. Treat unmodeled task behavior as unknown for reuse decisions.

## Generalize only the parts that transfer

Use a small workspace index of definitions, uses and typed relationships. Each record needs a namespace, identity, source location, conditions, target, evidence source and completeness. Keep name comparison specific to the domain. Resolve against the same snapshot and retain all candidate locations when ambiguous. Report missing, ambiguous, incompatible and unresolved separately.

| Producer | Consumer | First check |
|---|---|---|
| C# task parameters | XML invocations | Missing required field, unknown field, invalid literal |
| Configured tag catalog including plugins and native declarations | C++ or exported asset tag literals | Missing tag only with complete catalog and redirects |
| Unity asset metadata | Serialized scene or prefab references | Duplicate GUID, missing metadata after move, unresolved project GUID |
| CI environment declarations | Literal application configuration reads | Undeclared required keys within a known deployment profile |

Cache extracted records by input content, extractor version and configuration. Retain reverse references and unresolved lookups so adding a definition can repair a previous miss. Re-evaluate consumers of old and new names on moves, edits and deletions. Run workspace joins before filtering diagnostics to a diff. Test clean, warm and scoped runs for equivalent results. Keep language parsers in their packs and use existing read-only workspace interfaces.

Unity documents [metadata and stable IDs](https://docs.unity3d.com/6000.0/Documentation/Manual/AssetMetadata.html), [static and dynamic importer dependencies](https://docs.unity3d.com/6000.0/Documentation/Manual/AssetDatabaseRefreshing.html) and [AssetDatabase.GetDependencies](https://docs.unity3d.com/6000.0/Documentation/ScriptReference/AssetDatabase.GetDependencies.html). Compare direct references with direct queries. Account for built-ins, packages and generated assets. A reference graph alone does not describe a player build.

## When can CI reuse output?

**Start in shadow mode.** Predict affected jobs, explain each decision and compare with actual engine work. Preserve the normal CI path while gathering evidence.

| Change | Proposed recommendation | Reason |
|---|---|---|
| Known texture edit with matching import profile | Reimport and consider incremental cook of impacted packages | Follow recorded cook dependencies for this target |
| External data file read by a custom cook step with no declaration | Expand validation to that step's full scope | A missing edge can hide a stale output |
| Added C++ file or new reflected type in a previously unreflected header | Refresh UBT discovery before deciding compile scope | Cached target data may omit new inputs |
| Shared header, build rules, generated code, toolchain or target change | Re-evaluate affected compile actions and dependent jobs | Prior action keys or dependency scans may be invalid |
| Unknown macro, stale inventory, missing plugin or incomplete mapping | Return unknown and use normal broader CI | An empty affected set is inconclusive |

Epic's [cooking development reference](https://dev.epicgames.com/documentation/unreal-engine/cplusplus-cooking-development-reference) distinguishes direct and transitive package build dependencies, configuration, functions and explicitly declared external files. Keep runtime references, build dependencies and chunk membership distinct. A useful first advisory is a known external input to a cook step with no corresponding dependency in the captured manifest. Allow declarations elsewhere and indirect wrappers before diagnosing a missing declaration.

[UBT build configuration](https://dev.epicgames.com/documentation/unreal-engine/build-configuration-for-unreal-engine) lists makefile invalidation events and discovery refresh. Re-gathering the action graph need not force a full recompile. Respect compiler dependency data, generated headers, precompiled headers, unity batches and target-specific flags.

For a candidate reuse decision require a known successful baseline, matching engine, toolchain, plugins, target, configuration, relevant environment and command inputs, complete changed paths and dependency coverage, and available validated outputs. Traverse affected edges in both old and new graphs using their actual invalidation semantics. Never skip an opaque action based only on file extensions or absence of visible references.

Replay changes against clean and incremental builds. Seed deleted inputs, renamed packages, changed config, modified importers and an undeclared external file. Compare package inventories, relevant cooked data and compile products, normalizing only demonstrated nondeterminism. Record missed invalidations, unnecessary rebuilds, unknowns and elapsed time. A missed invalidation disqualifies that class of reuse pending investigation. Retain periodic clean comparisons.

## Content and asset inspection

**UnrealAssetStringify is the correct name.** [Epic's UE 5.9 release notes](https://dev.epicgames.com/documentation/unreal-engine/unreal-engine-5-9-release-notes) confirm JSON on stdout and diagnostics on stderr as a change in that release. [Source inspection](unreal-cook-research.md#unrealassetstringify) confirmed a cooked input can exit successfully without JSON. Use the tool for supported source packages and validate output explicitly.

Use [Asset Registry queries](https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/AssetRegistry/AssetRegistry/IAssetRegistry/GetDependencies/1?application_version=5.5) to verify dependency categories. Compare with [Lintpile's package reader](../crates/lintpile-unreal/src/uasset.rs). Name-table matches are candidates. Distinguish missing payloads and truncated prefixes from confirmed corruption. Use [Asset Manager](https://dev.epicgames.com/documentation/unreal-engine/asset-management-in-unreal-engine) and cooked manifests to validate chunk budgets, duplicated content and new hard dependency chains. Treat a lack of known incoming edges as insufficient to delete assets.

### Texture efficiency

Read bounded image headers before decoding pixels. Start with PNG dimensions. Inspect each axis independently, reject zero dimensions and handle malformed or truncated input without large allocations. Test 1024×512, 1000×512, 1023×512 and a deliberately non-power-of-two UI atlas.

[Epic's texture editor reference](https://dev.epicgames.com/documentation/unreal-engine/texture-asset-editor-in-unreal-engine) distinguishes mip support, streaming, compression and padding. For a profile requiring power-of-two streaming, 1000×512 is divisible by four but fails the power-of-two test. UI, lookup tables and textures padded on import may be intentional exceptions. Use imported dimensions and target settings where available. Without those, report a source-only advisory. Never automatically resize artwork.

Check maximum dimensions, mip policy, compression block alignment and estimated memory independently. Sum block-rounded mip sizes for the actual target format, layers and faces. Distinguish disk size, full mip allocation and resident memory. Validate estimates against engine reports before enforcing budgets.

## Portable names and multi-VCS snapshots

[Lintpile's file pack](../crates/lintpile-files/src/lib.rs) already checks Windows device names, punctuation, trailing spaces and dots, a relative UTF-8 byte budget (default 220), and lowercased full-path collisions among scanned files. Extend it with explicit destination profiles.

- [Windows naming rules](https://learn.microsoft.com/en-us/windows/win32/fileio/naming-a-file) include control characters and superscript device aliases such as `COM¹.txt`. Check every component including directories. [Path limits](https://learn.microsoft.com/en-us/windows/win32/fileio/maximum-file-path-limitation) depend on the API and long-path opt-in. Model absolute workspace, cook, archive extraction and staging roots separately, including generated suffixes, UTF-16 units and terminators where relevant.
- [Apple's APFS guide](https://developer.apple.com/library/archive/documentation/FileManagement/Conceptual/APFS_Guide/FAQ/FAQ.html) describes case variants and normalization behavior. Keep original spelling. Test composed and decomposed accents, case-only renames, directory aliases such as Art/a and art/b, and file-versus-directory conflicts. Mark approximate comparisons as potential conflicts. Configure component and path byte budgets for the destination filesystem.
- Compare the entire proposed inventory before checkout where possible. Detect changed paths colliding with untouched paths and references whose spelling works locally but fails on case-sensitive workers. Report both owners and suggested rename steps. Avoid automatic renames that can break serialized references.

The [VCS interface](../crates/lintpile-vcs/src/lib.rs) already includes Git, Perforce, Lore and filesystem providers. Its changed-path list cannot alone express a reproducible proposed submission. Add capability discovery, base and proposed identities, old and new paths, change kinds, inventory completeness and access to exact bytes. Distinguish unavailable, unmapped, deleted and empty. Keep checks read-only.

| Provider | Required fixture |
|---|---|
| [Git index](https://git-scm.com/docs/git-ls-files) | Partially staged content, staged config, unmerged paths, deletions, case-only moves and LFS pointers |
| [Perforce changelists](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/p4_describe.html) and [client mappings](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/p4_where.html) | Distinguish opened files, numbered pending changes, shelves and submitted revisions. Test excluded mappings, spaces, moves and shelf bytes different from workspace bytes |
| Lore | Verify wrapper output with studio fixtures including spaces and non-ASCII names. Current whitespace splitting and pending semantics need validation |
| Filesystem or CI manifest | Full scan without VCS, or explicit inventory plus content and change metadata. Refuse unsupported historical comparisons |
| [Unity Version Control shelves](https://docs.unity.com/en-us/unity-version-control/workflow/shelve-changes) | Candidate future adapter once representative changesets and shelf fixtures are available |

The current Perforce and Lore providers use the same listing for working and staged scopes. Do not label these as verified shelves. Compare equivalent synthetic submissions across providers and assert identical normalized findings, including when a changed C# task invalidates untouched XML.
