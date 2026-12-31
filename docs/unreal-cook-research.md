# Unreal incremental cook checks and asset inspection

Source review, 2026-12-23. This supplements the [game CI design](game-ci-research.md). No engine executable, plugin or project cook was run. The pinned source links were publicly readable at review time. Access can change. Recheck the exact studio fork before enabling enforcement.

| Snapshot | Evidence inspected |
|---|---|
| [Epic 5.6.1 release](https://github.com/UnrealEngine/UnrealEngine/commit/6978b63c8951e57d97048d8424a0bebd637dde1d) | [Object hooks](https://github.com/UnrealEngine/UnrealEngine/blob/6978b63c8951e57d97048d8424a0bebd637dde1d/Engine/Source/Runtime/CoreUObject/Public/UObject/Object.h#L298), [cook events](https://github.com/UnrealEngine/UnrealEngine/blob/6978b63c8951e57d97048d8424a0bebd637dde1d/Engine/Source/Runtime/CoreUObject/Public/Cooker/CookEvents.h#L21-L107), [class filters](https://github.com/UnrealEngine/UnrealEngine/blob/6978b63c8951e57d97048d8424a0bebd637dde1d/Engine/Config/BaseEditor.ini#L421-L438) |
| [Linked repository, 5.9.0 snapshot](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Build/Build.version) | [Object hooks](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Source/Runtime/CoreUObject/Public/UObject/Object.h#L268-L299), [cook events](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Source/Runtime/CoreUObject/Public/Cooker/CookEvents.h#L21-L110), configuration loading, class policy and package inspection below |

## What to detect in C++

Start with an inventory of override and registration sites. Resolve declaring type, inherited behavior, active build definitions, event and target before attributing risk. For each candidate, show the input, how it can affect an output, the declaration found or missing, unresolved calls and the affected configuration. An incomplete analysis should leave eligibility undecided.

| Proposed check | Evidence worth surfacing | Cases that should stay quiet or require review |
|---|---|---|
| PreSave, PreSaveRoot, PostSaveRoot | A cook-reachable path reads external state and changes serialized data or shared state. In `bForce || !Context.IsCooking()`, the force branch can still run during cook. | Early returns can exclude cooking. A read-only counter, unrelated log or cleanup restoring temporary state is different from writing the payload. WITH_EDITOR alone does not exclude editor-hosted cooks. |
| OnCookEvent | A required dependency is registered only in a different event, a path bypasses registration, or an override drops a required parent behavior. | The base hook is empty. A class may have no extra inputs, use automatic tracking or delegate to a helper. Follow Super and wrappers where resolvable. |
| Serialize, additional files and package selection | External input affects archive bytes or a sidecar without a matching build dependency. Check generated file inventories separately. | Branching on IsCooking is normal. A dependency for input A says nothing about input B. [UAssetManager::ModifyCook](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Source/Runtime/Engine/Classes/Engine/AssetManager.h#L837-L864) affects package selection. Analyze it separately from per-object serialization. |
| TMap or TSet traversal | Iteration order reaches an ordered archive, concatenated string, rolling digest or first-wins selection. | Membership, count and order-independent reductions are poor matches. Account for downstream canonicalization, stable tie-breaking and mutation after sorting. |
| Global delegates and package splitters | State written for one package is read while generating another, or generated membership depends on which packages ran. | Registration alone establishes an observation point. Require evidence of state transfer before alleging a defect. Test single-worker, multi-worker and skipped-package cases. |

The highest-confidence first rule is **dependency registration proven unreachable during PlatformCookDependencies**. Both inspected event headers restrict AddLoadBuildDependency and AddSaveBuildDependency to this event. The callback can run for dependency collection without the usual save hooks, and can also run during editor saves. Check event constraints and target guards separately. A resolved call under an explicit exclusion of that event has stronger evidence than a missing text match.

Load dependencies also affect consumers incorporating the loaded data. Save dependencies concern the package output. A runtime reference is a separate relationship. The [5.9 serialization context](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Source/Runtime/CoreUObject/Public/UObject/ObjectSaveContext.h#L364-L392) provides another registration path. Use version-specific symbols. [Epic's cooking reference](https://dev.epicgames.com/documentation/unreal-engine/cplusplus-cooking-development-reference) describes automatic tracking for some configuration reads and manual tracking for external files. [TMap ordering](https://dev.epicgames.com/documentation/unreal-engine/map-containers-in-unreal-engine) motivates order-sensitive checks. Verify output differences before attributing a cache miss to iteration.

No Wwise, Flow or Houdini version was inspected. Do not ship vendor exemptions or denials based on the plugin name or on a class containing both a hook and a dependency call.

## Class filtering and CustomConfig

Both reviewed BaseEditor configurations document three settings under `[CookSettings]`. [5.9 defaults](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Config/BaseEditor.ini#L437-L478) and [filter construction](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Source/Editor/UnrealEd/Private/EditorDomain/EditorDomainUtils.cpp#L1227-L1516) show why an inventory of leaf classes is insufficient.

- `IncrementalClassScriptPackageAllowList` selects script packages through path rules, including engine and plugin scope.
- `IncrementalClassAllowList` can enable superclasses. Preview the expanded set before proposing a change.
- `IncrementalClassDenyList` excludes descendants and takes precedence. Resolve redirected class paths and show inherited decisions.

The 5.9 implementation reads the editor configuration through GEditorIni. [Command-line parsing](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Source/Runtime/Core/Private/Misc/ConfigCacheIni.cpp#L6865-L6904) supports `-CustomConfig=Name` when command-line overrides are compiled in. [The hierarchy](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Source/Runtime/Core/Public/Misc/ConfigHierarchy.h#L22-L41) identifies a project layer at `Config/Custom/Name/DefaultEditor.ini` and platform-specific layers. The option selects a name. Do not pass an arbitrary INI filename or assume UAT forwards it to every worker.

### Proposed pre-cook experiment

1. Emit a sorted report before engine startup with source revision, plugin inventory, analysis version, platform, effective classes, incomplete coverage and the reason for each recommendation. Keep owner, expiry and justification for reviewed exceptions in a sidecar.
2. In a disposable CI project, apply a reviewed overlay and record the effective merged arrays and resolved class decisions from the actual cooker and workers. Include conflicts, inherited settings, redirects and platform overrides. Detect a stale plugin inventory or an ignored override before reusing output.
3. Include policy and relevant inputs in the orchestration cache key. Separately test the engine's own invalidation by changing just the policy with warm data. An external manifest digest alone cannot prove engine invalidation.
4. Compare an incremental run with a clean run for the same revision and target. Change only one input at a time, including sidecars and dependencies of skipped packages. Compare package membership, generated files and meaningful payloads. Capture package skip and recook reasons where available. Class attribution can be many-to-many.
5. Keep generation advisory until those comparisons pass for the specific engine, plugins and cook mode. Unknown classes and stale evidence trigger ordinary broader validation. A lint pass must never grant incremental eligibility automatically.

## UnrealAssetStringify

The [5.9 entry point](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Source/Programs/UnrealAssetStringify/Private/UnrealAssetStringify.cpp#L37-L54) accepts a file path. Default output is UTF-8 JSON to stdout with diagnostics on stderr. Optional `--save` selects file output and `--force` permits overwriting. Prefer the default stream in read-only workflows.

[The loading path](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Source/Programs/UnrealAssetStringify/Private/UnrealAssetStringify.cpp#L188-L253) creates a package and linker with verification and engine version checks disabled. It loads objects and passes the package to [JsonObjectGraph](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Source/Runtime/Experimental/JsonObjectGraph/Private/JsonObjectGraph/Stringify.cpp#L9-L14). [The implementation](https://github.com/UnrealEngine/UnrealEngine/blob/57158df66100894d30bfab1ef1050c8ca62b4707/Engine/Source/Runtime/Experimental/JsonObjectGraph/Private/JsonStringifyImpl.cpp#L41-L79) skips bulk data during reference discovery. Do not infer that a successful dump verifies the engine version, all external payloads or cook completeness.

**Cooked packages can produce a warning, exit success and no JSON** in the inspected code. Classify that as unsupported when confirmed. Treat unexplained empty output as incomplete. Require successful status, bounded output, valid JSON and expected structure before accepting facts. Keep raw outputs local. Measure tool startup and run only in an explicit engine-enabled job. Use cached facts for ordinary scans.

Remaining runtime work includes capturing both streams and exit status on an uncooked texture, Blueprint, map, cooked package, missing dependency and truncated copy. Check repeatability, editor-only fields, schema stability and external data handling before promoting a rule. No proprietary fixtures belong in the public corpus.

The [UE6 development branch review](ci-toolchains.md#buildgraph-source-review) found a different cooked result and additional batch and daemon protocols. Keep the 5.9 behavior scoped to that snapshot.

## Check a required package list before cooking

For a job that promises to supply **at least one explicit package**, have the producer name its input `batch.unreal-required-packages.txt`. Pass those same bytes to the cook using `-PackageListFile=` after checking them:

```sh
lintpile check --require-source batch.unreal-required-packages.txt
```

Use an explicit, included path and check both the exit code and that the file was scanned with the Unreal pack enabled. `unreal/required-cook-list` is an opt-in contract, not a check of every text file. Write UTF-8, optionally with a leading BOM. Put one long package name per line with a mount and at least one further component. In this contract components use letters, digits, underscores or hyphens. For example:

```text
# Changes for this build
/Game/Maps/Arena # map
/Tools/FX/Trail_2
```

Blank lines and text from `#` through the end of each line don't contribute entries. A comment-only list is an error under this contract. A disk filename, object path or malformed entry still fails beside valid rows. Use a different name for general commandlet syntax, directory selectors, exclusions like `-NeverCookListFile=` or a job where no entries is legitimate. Never infer that an empty list means it is safe to skip a required build.

A valid name does not establish that the package exists, that the selector was used or that the cook is narrow. Other roots, fallback settings, plugin content and dependencies can change the selection. Compare actual package identities and instigators with the target's expected scope separately. The check does not start the engine or change cook flags.
