# From game projects to production handoffs

Start with an opt-in portability check for editorial deliveries. A timeline can work on the editor's machine and lose its media when delivered to another studio. Lintpile can inspect the delivery manifest in CI without opening an editor or downloading the referenced media. This page records experiments and proposals. Today's [media corpus](benchmarking.md#editorial-and-vfx-fixtures) runs only existing rules.

## What the samples reveal

We scanned the [pinned sparse selections](../corpus/sources.toml) on Windows. Counts are regression baselines for these fixtures, not estimates of production defect rates.

### Editorial, including picture and sound

In [OpenTimelineIO sample data](https://github.com/AcademySoftwareFoundation/OpenTimelineIO/tree/8d601ce3c8591942306ffb65d46acddec9c6fb7b/tests/sample_data), Python's standard JSON decoder read 12 of 13 timelines. It stopped at an unquoted `Inf` in `big_int.otio`. Record this as a parser coverage gap and check compatibility with the upstream reader before judging the file.

Recursively counting dictionaries by `OTIO_SCHEMA` yielded 45 external references across five files, 44 missing-reference objects and two generators. These are occurrences, including nested objects. A [missing reference](https://opentimelineio.readthedocs.io/en/latest/api/python/opentimelineio.schema.html) describes the timeline's state and cannot establish that a specific file is absent.

Comparing `files/no-absolute-paths` locations from JSON output with the lines containing `target_url` gave the following result.

| Evidence | Occurrences | Matching warning lines |
| --- | ---: | ---: |
| Slash-rooted external targets in `effects.otio` | 20 | 20 |
| Local file URIs in four other timelines | 25 | 0 |
| Other lines in `effects.otio` | — | 17 |

All 37 warnings came from one timeline. The 17 other lines may be useful for general hygiene. They don't identify external targets. The [manifest](../corpus/media.toml) records the current count so changes prompt review.

**First experiment.** Given an explicit portable-delivery policy, report external targets tied to a workstation, with the clip, field and reason. Treat a configured shared mount as acceptable. Preserve relative references, generators and placeholders. Report unknown schemes or unsupported schema versions separately as coverage gaps. Never fetch a URL or rewrite a path. Test identical basenames in different directories, escaped spaces, Windows drives, UNC shares, proxy alternatives and intentionally offline edits. Compare against an upstream reader and hand-labeled examples before enabling warnings.

### Animation and visual effects

The [OpenUSD checker fixtures](https://github.com/PixarAnimationStudios/OpenUSD/tree/3d49ffee96f05243d9958512fc414b4f28c81cd2/pxr/usdValidation/bin/usdchecker/testenv/testUsdChecker) include a clean control, an asset pointing to a nonexistent image and a broken layer reference. Lintpile scanned 18 files and emitted ten trailing-whitespace and two final-newline findings. It didn't identify either broken dependency.

Use [usdchecker](https://openusd.org/release/toolset.html) for scene validation. A useful Lintpile extension would compare a dependency export from an agreed [resolver context](https://openusd.org/release/api/class_ar_resolver.html) with the files in a delivery. Sparse checkouts omit assets by design. Only a declared complete inventory can support a missing-file finding.

### Other applications worth testing

- **Color finishing** — Compare shot settings with the approved [OpenColorIO configuration](https://opencolorio.readthedocs.io/en/latest/guides/using_ocio/using_ocio.html), respecting aliases. Leave config validation to `ociocheck`.
- **Render farms** — Compare a job's expected frame range, step and views with a delivery inventory. Use [EXR header reports](https://openexr.com/en/latest/bin/exrheader.html) to spot changes in resolution or channels within a shot. Exclude declared handles and partial rerenders.
- **Software delivery** — Compare deployment references to packaged resources or build flags to a versioned catalog. The same checks can catch omitted templates and misspelled configuration keys in services and desktop apps.

## What Microsoft Unity Analyzers adds

[Project Auditor](project-auditor.md) sees compiled code and imported assets. [Microsoft's analyzers](https://github.com/microsoft/Microsoft.Unity.Analyzers/blob/7ebcc4ade8c5bb9f0c4d4a638d5ab495ae830765/doc/index.md) use Roslyn's C# semantics. Lintpile can contribute project context, target configuration and cross-file checks. Prefer consuming compiler findings when a rule depends on symbol resolution.

**Prioritize catalog-backed typos.** [UNT0043](https://github.com/microsoft/Microsoft.Unity.Analyzers/blob/7ebcc4ade8c5bb9f0c4d4a638d5ab495ae830765/src/Microsoft.Unity.Analyzers/ConditionalCompilationSymbolTypo.cs#L54-L198) handles single edits including adjacent swaps, preserves numeric components and declines ambiguous suggestions. Its [tests](https://github.com/microsoft/Microsoft.Unity.Analyzers/blob/7ebcc4ade8c5bb9f0c4d4a638d5ab495ae830765/src/Microsoft.Unity.Analyzers.Tests/ConditionalCompilationSymbolTypoTests.cs#L139-L271) supply useful negative cases. Apply this to declared build flags, export presets or color spaces. Collect all relevant targets and local definitions first. Suppress accepted aliases, short names and version variants. With an incomplete catalog, abstain. Suggest a unique candidate without autofixing.

In the pinned Unity Boss Room sample, ast-grep queries for C# `method_declaration` and `preproc_if` found 1,162 declarations and 37 conditional blocks across a selection of 204 C# files. Of these blocks, 36 used `UNITY_EDITOR` alone or with `DEVELOPMENT_BUILD`. One used `NETCODEFORGAMEOBJECTS_1_5_2_OR_1_6_0`. Preserve that versioned flag as a negative control. Pair it with a synthetic transposition in `UNITY_EDITOR` and a two-candidate ambiguity test. This was a structural inventory. We didn't run Roslyn or infer a defect from spelling frequency.

## Reproducing the Unity experiments

```sh
mise run probe-unity
mise exec -- python -B scripts/setup_corpus.py
mise run probe-unity --boss-room
```

The first command runs synthetic controls offline. Setup installs the default source samples and can be skipped for an existing clean [pinned checkout](../corpus/sources.toml). The [probe](../scripts/probe_unity.py) checks its origin, commit, sparse selection, working tree and Unity version. It edits only temporary copies. It uses ast-grep 0.51.4 and was tested with Python 3.12.9 on Windows against Boss Room at the pinned revision with Unity 6000.0.52f1.

**Decision.** Keep both checks experimental. We expected additional context to eliminate lookalikes while preserving two injected errors. A missed mutation or a warning on an unknown receiver would rule out the corresponding matcher. Both controls passed. Production use still needs independent evidence for the target symbols and receiver types.

| Stage | Synthetic controls | Boss Room |
| --- | ---: | ---: |
| Conditional symbol occurrences | 4 | 62 |
| Direct class methods named Update or OnDestroy, ignoring case | 10 | 54 |
| After conservative signature checks | 4 | 39 |
| After receiver and version checks | 2 | 2 |

**Symbols.** The three observed spellings form a deliberately closed test catalog. A case change in the first editor guard in `SpecialFXGraphic.cs` produced exactly one suggestion at line 6. A synthetic adjacent swap also matched. Adding the spelling as a valid flag or withholding the catalog removed the suggestion. Files with local defines or undefines are skipped conservatively. The edit predicate agreed with an independent generator on 3,969 ordered pairs over a two-letter alphabet up to length five. The unchanged sample is a consistency check because it supplied the catalog. To measure precision, collect independent build configurations across platforms and hold out projects.

**Callbacks.** The structural query visited 1,085 methods directly inside class declaration lists. This scope is narrower than the earlier all-method inventory. We supplied one manually reviewed receiver, [UpdateRunner](https://github.com/Unity-Technologies/com.unity.multiplayer.samples.coop/blob/1299ba4fc97d83b634e7d32a86c438ba668d7f9c/Assets/Scripts/Infrastructure/UpdateRunner.cs#L11-L81). Its two methods were classified as implicitly called. Lowercasing the initial letter of Update produced a casing suggestion at line 81 and preserved OnDestroy at line 24. An unknown version or empty receiver list disabled callback classification in the controls. The remaining 37 signature matches have no verdict. A path and class name can collide across namespaces. Require resolved type identities and verify registration or engine dispatch before suppressing diagnostics. No Roslyn or Unity runtime was involved.

Other patterns depend on stronger evidence.

- [Callback casing](https://github.com/microsoft/Microsoft.Unity.Analyzers/blob/7ebcc4ade8c5bb9f0c4d4a638d5ab495ae830765/src/Microsoft.Unity.Analyzers/ImproperMessageCase.cs#L49-L90) and [implicit usage](https://github.com/microsoft/Microsoft.Unity.Analyzers/blob/7ebcc4ade8c5bb9f0c4d4a638d5ab495ae830765/src/Microsoft.Unity.Analyzers/MessageSuppressor.cs#L64-L88) belong together. For plugin entry points in Blender or editorial tools, use the host version, registration, receiver type and signature before warning about casing or suppressing an unused-method report.
- [Repeated mesh access](https://github.com/microsoft/Microsoft.Unity.Analyzers/blob/7ebcc4ade8c5bb9f0c4d4a638d5ab495ae830765/src/Microsoft.Unity.Analyzers/MeshArrayPropertyInLoop.cs#L54-L76) distinguishes reads from simple writes and limits duplicate findings. A render-loop equivalent needs evidence that the receiver stays fixed and the accessor is costly.
- [Discarded coroutine results](https://github.com/microsoft/Microsoft.Unity.Analyzers/blob/7ebcc4ade8c5bb9f0c4d4a638d5ab495ae830765/src/Microsoft.Unity.Analyzers/UnusedCoroutineReturnValue.cs#L43-L67) suggest a check for render tasks that require explicit scheduling. Only flag an API with a verified scheduling contract. Some APIs start work immediately.
