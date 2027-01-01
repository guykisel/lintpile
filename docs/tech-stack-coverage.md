# Stack coverage and gaps

Use this map to find the producer, consumer and missing inputs behind a failure. A language grammar, a target detector, a registered rule and a validated build are different kinds of coverage. The gaps below are questions to investigate, not roadmap commitments.

## Check the actual installation

1. Run `lintpile context` in the affected project. Record engine version, VCS and effective targets. Check the binary's [pack features](vendoring-and-distribution.md).
2. Run `lintpile rules --format json` and `lintpile explain <id> --format json`. At `2b78ba8a74914bdc764b19298fb889f075ef43d4` the Windows release CLI listed 74 rules in a clean temporary project versus 75 here. The extra `project/rust-version-threshold` comes from repository policy, not a shipped Rust check.
3. Check the path, grammar, filters and target requirements with an isolated positive. Inspect [source coverage](../README.md#source-coverage-and-ci) as well as findings. A registered rule need not run. A corpus sample need not exercise the rule.

**Implemented** names a specific shipped check, not full language support. **Partial** means a subset or detection only. **Experimental** needs comparison with the consuming engine. **Corpus-only** means samples, not domain checks. **Not covered** means no dedicated check identified; generic checks may still apply.

## Shared coverage

| Owner | What to look for | Boundary |
| --- | --- | --- |
| [Files](../crates/lintpile-files/src/lib.rs) | Encoding, line endings, whitespace, merge markers, suspicious Unicode, absolute and nonportable paths, file size, executable bits and symlinks | Metadata is not content validation; hygiene edits require unsafe opt-in |
| [Smells](../crates/lintpile-smells/src/lib.rs) | YAML patterns, placeholder comments, file and config size, complexity, large classes, string branching, similar names and clones | Applicability varies by grammar and settings. JSON, YAML, HTML and CSS skip generic CST smells. A Tiled XML `.tsx` is not a TypeScript component |
| [Architecture](../crates/lintpile-arch/src/lib.rs) | Configured forbidden imports, dependency boundaries, cycles, coupling and instability | Import policy is separate from manifest edges. Include unchanged manifests when testing a selected module |
| [Unreal](../crates/lintpile-unreal/src/lib.rs) | Native source, build, configuration and package checks plus separate [YAML patterns](../crates/lintpile-unreal/src/cpp/patterns) | The three `unreal/cpp-*` YAML rules require UE 5.0 or later; `smells/unreal-unimplemented-macro` requires an Unreal target. Do not assume native checks share these gates |

## Unreal Engine

Unreal is a multi-language, multi-format ecosystem. Covering C++ alone misses many of the failures that break cooks, builds, and runtime performance.

| Sub-area | File / format | Current Lintpile coverage | Status | Key gaps / opportunities |
| --- | --- | --- | --- | --- |
| **Gameplay & core C++** | `.h`, `.hpp`, `.cpp` and [related extensions](../crates/lintpile-core/src/fs.rs) | `unreal/cpp-check-side-effect`, `unreal/cpp-hardcoded-game-path`, `unreal/cpp-include-engine-h`, `unreal/cpp-tick-synchronous-load`, `unreal/cpp-using-namespace-header`, `smells/unreal-unimplemented-macro`, plus C++ smells | Partial | Distinguish lexical nesting from runtime Tick execution (deferred lambdas, helper chains); preprocessor/macro awareness; UE version deprecation checks |
| **Reflection & GC** | `UCLASS`, `USTRUCT`, `UPROPERTY`, `UObject` | `unreal/cpp-generated-include-order`, `unreal/cpp-raw-uobject-member`, `unreal/cpp-stl-uobject-container`, `unreal/cpp-transient-gc-note` | Partial | `TObjectPtr` migration rules by UE version, container/map edge cases, `UHT` parity |
| **Module & plugin build definitions (C#)** | `*.Build.cs`, `*.uplugin` | `arch/forbidden-dependency`, `arch/no-circular-dependencies`, `arch/high-coupling-nccd`, `arch/unstable-dependency` | Partial | `*.Target.cs`, conditional `if (Target.bBuildEditor)` evaluation, optional/private vs public dependency semantics |
| **BuildGraph XML** | `*.xml` | `unreal/buildgraph-cycle`, `unreal/buildgraph-incomplete-expansion`, `unreal/buildgraph-duplicate-node`, `unreal/buildgraph-undefined-ref`, `unreal/buildgraph-xml-error` | Experimental | Compare active nodes/edges with Unreal's preprocessed output; macro writes and extensions; studio task schema validation (`C#` task registration vs XML attributes) |
| **Configuration & redirects** | `*.ini` (`DefaultEngine.ini`, etc.) | `unreal/ini-dev-cvar-in-config`, `unreal/ini-duplicate-key`, `unreal/ini-invalid-redirector`, `unreal/ini-syntax-error` | Partial | Cross-file INI inheritance/override resolution, platform-specific config hierarchies, verifying redirector targets exist |
| **Package assets & maps** | `*.uasset`, `*.umap` | `unreal/uasset-circular-reference`, `unreal/uasset-editor-only-ref`, `unreal/uasset-excessive-hard-refs`, `unreal/uasset-invalid-header`, `unreal/uasset-object-redirector` | Experimental | [Header samples](benchmarking.md#unreal-package-versions) include UE 4.18 and 5.0–5.9 samples; no UE6 package coverage yet; Asset Registry comparison and cook validation still open (see [Unreal cook research](unreal-cook-research.md)) |
| **Project descriptor** | `*.uproject` | Target version detection (`lintpile context`) | Partial | Plugin enable/disable validation, engine association mismatches |
| **Shaders & materials** | `.usf`, `.ush`, `.hlsl` | Generic `files` only | Not covered | Include cycles, platform-specific intrinsics, material/shader permutation checks |
| **Automation & tooling** | UAT/UBT C# scripts, Python editor scripts | Generic C#/Python smells only | Not covered | Build-script conventions, editor-only API leaks |
| **Blueprint Tick paths** | Versioned `*.unreal-widget.json`, `*.unreal-actor.json`, `*.unreal-component.json` from the [editor exporter](../scripts/export_unreal_widget.py) | `unreal/tick-actor-query`, `unreal/widget-tick-default-write` | Partial | [Opt-in profiling hints](unreal-widget.md), not general graph analysis or measured frame cost |
| **CookList preview** | `*.unreal-cook-preview.json` | [UE 5.9 native capture](unreal-cook-preview.md) | Experimental | One printed instigator per listed package, not a final cook |
| **Cook selection** | `*.unreal-cook-selection.json` | [Root budgets and instigator paths](unreal-cook-selection.md) | Partial | Needs complete effective config, mounts and selected packages |
| **Asset validation coverage** | `*.unreal-validation.json` | [Validation obligations and results](unreal-validation.md) | Partial | Requires complete trusted observations, not just process exit status |
| **Other Unreal snapshots** | `*.unreal-input.json`, `*.unreal-launch.json`, `*.unreal-cues.json` | [Enhanced Input defaults](unreal-input.md), [launch references](unreal-launch.md), [Gameplay Cue providers](unreal-cues.md) | Partial | Checks depend on the exported mode or project configuration; asset presence alone is insufficient |
| **Other Blueprint formats, data and localization** | Arbitrary Blueprint text, DataTables, `.po`/`.locres` | No dedicated semantic checks for these inputs | Not covered | Soft/hard reference hygiene, localization formatting/player text checks (see [player text review](player-text-review.md)) |

Looking for `GameplayStatics.GetAllActorsOfClass` on Tick? [Export the Blueprint and check the snapshot](unreal-widget.md#export-from-ue-59). The query hint follows direct execution links from `Tick` on widgets or `ReceiveTick` on Actors and ActorComponents. Components must start with Tick enabled. Scanning a raw `.uasset` or `.umap` checks package metadata, not these execution paths.

## Unity

| Sub-area | File / format | Current Lintpile coverage | Status | Key gaps / opportunities |
| --- | --- | --- | --- | --- |
| **Assembly definitions** | `*.asmdef` | `arch/forbidden-dependency`, `arch/no-circular-dependencies`, `arch/high-coupling-nccd`, `arch/unstable-dependency` | Implemented | `*.asmref`, GUID-only references (see `unity-bossroom` corpus note), `defineConstraints` conditional compilation |
| **Gameplay & editor C#** | `*.cs` | Generic C# YAML smells (`empty-catch`, `lbyl-contains-key`, `not-implemented`, `tautological-assert`) | Partial | Unity-specific API/lifecycle checks (`Update` allocations, `FindObjectOfType`, `Editor`-only leaks into runtime) |
| **Asset metadata & GUIDs** | `*.meta` | Generic `files` only | Not covered | Duplicate GUIDs, orphaned `.meta` files, missing `.meta` for tracked assets |
| **Scenes / prefabs / assets** | `*.unity`, `*.prefab`, `*.asset` | Generic `files` only | Not covered | Missing script GUIDs, broken prefab/asset references |
| **Packages & shaders** | `Packages/manifest.json`, `.shader`, `.hlsl` | Generic `files` only | Not covered | Package version pin rules, shader portability |

## Godot

| Sub-area | File / format | Current Lintpile coverage | Status | Key gaps / opportunities |
| --- | --- | --- | --- | --- |
| **Project metadata & sidecars** | `project.godot`, `*.uid` | Detect target; compare script UID when resolving a signal receiver | Partial | Duplicate/missing UIDs, export settings hygiene |
| **GDScript** | `*.gd` | Check direct script for missing handler names | Partial | CST/syntax support, `class_name` dependency graph, Godot 3→4 migration checks |
| **Scenes & resources** | `*.tscn`, `*.tres` | [Signal connections](../crates/lintpile-smells/src/godot.rs) in text scenes | Partial | Broken `ext_resource` paths/UIDs, circular scene instancing |

### Missing signal handlers

Run `lintpile check` at the Godot 4 project root with the `yaml` feature or use
`lintpile-smells`. `godot/missing-signal-handler` points to the method in a
format-3 `.tscn` and links the receiver. For example, a button might still
connect `pressed` to `_on_pause_pressed` after a switch to `toggled`. Check
both signals in the editor before reconnecting or removing anything. The rule
never changes the scene.

The warning is evidence of a missing **name**, not a simulation of dispatch.
It checks simple editor-written connections with ASCII `_on_` names. The
receiver must be the root (`.`) or a local node identified by its full path
from that root, without crossing scene instances. The attached external
`res://` script must extend `Node`, `Node2D`, `Node3D` or `Control` directly.
Only blank lines, comments and one simple `class_name SettingsPanel` declaration
(ASCII identifier on its own line) may precede `extends`. A script resource UID needs a matching
`.gd.uid`. Even a comment mentioning the name can hide a stale connection.
Script replacement elsewhere can invalidate the inference. Use editor and
runtime checks for inherited scenes, instanced receivers, C#, binds, payloads,
custom bases and dynamic behavior.

Keep the descriptor, scene, script and sidecar in scope. The graph revisits
unchanged scenes on script edits, including in the Git index. If the active
check sees a `.tscn` and a nested `project.godot`, it skips signal analysis
rather than resolving `res://` against the wrong project. This counts as one
partial inventory: `--require-source` blocks normal enforcement and baseline
writes are refused even in shadow mode. Scan each project separately. Missing
inputs and unsupported forms can still yield no warning; source coverage does
not measure how many connections were resolved.
See the [offline controls](../crates/lintpile-cli/tests/regression/godot.rs).

## Languages and toolchains

[Project-defined state keys](customizing-lintpile.md#cross-file-state-keys) connect bare and receiver-qualified Python and JavaScript calls across declared sources. Test a misspelling against an external provider or shared key before treating it as a broken quest. This does not analyze dialogue control flow.

The [embedded pattern registry](../crates/lintpile-smells/src/patterns/mod.rs) lists dedicated language packs. Other grammars can support custom rules without shipping language-specific patterns. Check [routing](../crates/lintpile-smells/src/lib.rs), including header heuristics and interpreter detection, before extending this list.

| Language | Dedicated coverage | Boundary to challenge | Sample or control |
| --- | --- | --- | --- |
| Rust | Debug, TODO and unimplemented macros, manual membership, assertions; Cargo manifest graph | Optional, renamed and target-dependent edges; compare Clippy | `ripgrep`, `clippy-cases`, paired Rustlings exercises and solutions |
| C++ | Empty catches and assertions outside engine-specific patterns | Overloaded operators, macros and accidental Unreal activation | `cpp-catch2`, `clang-catches` versus Lyra |
| C# | Empty catches, dictionary lookup, unimplemented exceptions and assertions | Assignment versus read; no general solution graph or Roslyn binding | `csharp-exercises`, `unity-bossroom` |
| Python | Breakpoints, empty handlers, identity comprehensions, dictionary and path guards, unimplemented errors and assertions | [Conditional bindings](rule-validation.md#worked-example), aliases and writes | `python-flask`, `ruff-cases` |
| JavaScript | Console logging, debugger and empty catches | Intentional demo logs and locally bound console | `express-examples` |
| TypeScript | Similar to JavaScript plus assertions | Test JS and TS shadowing separately; compare ESLint | `typescript-ky`, `biome-cases` |
| Bash | Trace requests including leading `-ex` or `-o xtrace` | Later option groups, final state and intentional DEBUG guards | `bash-bats`, `docker-tracing` |
| Lua | Placeholder error strings | Ordinary prose, translated text and engine-specific dialects | `lua-socket`, `lua-high-scores`, `pallene-lua` |

## Other pipelines and opportunities

| Area | Evidence available | Question to test next |
| --- | --- | --- |
| [Game and asset samples](benchmarking.md#game-and-content-checks) | GameMaker, Tiled, glTF, Defold and libGDX samples; LÖVE also exercises Lua | Can a complete sample distinguish a missing external image or buffer from a sparse checkout? |
| [Media and VFX](media-pipelines.md) | Generic checks on pinned scene and timeline metadata | Which missing media references can a format-aware reader confirm? |
| [Build DSLs](game-dsls.md) and [console preflight](engine-tools-and-consoles.md) | Research, not built-in validators | Can an exported build plan establish which paths and tasks are active? |
| [Telemetry](telemetry-research.md) and [player text](player-text-review.md) | Research and examples, not general built-in semantic coverage | Can sink or localization context separate an actionable issue from ordinary text? |

When a pack, target gate or parser changes, update the affected row and link a distinguishing fixture or [pinned sample](benchmarking.md). Leave exact inventories to the CLI. For a gap, use the [technique registry](analysis-techniques.md) before deciding whether to add a rule.

## Omission markers in source

`smells/ai-placeholder-comment` looks for a known omission phrase inside a
comment that starts after only whitespace on its line. Trailing comments after
code are intentionally excluded. A standalone block comment may contain the
phrase on a later line. In grammar-backed files the rule uses the parser's
comment ranges, not delimiter-like text inside a string. Without a supported
grammar, the legacy line-prefix check
cannot reliably distinguish quoted data. Markdown `.md` files stay excluded.
A marker is a reason to inspect the change, not proof of authorship or deletion.

For `.ps1`, `.psm1` and `.psd1`, this check uses
[tree-sitter-powershell 0.26.6](https://github.com/airbus-cert/tree-sitter-powershell/tree/65ea6919e816a7ac142acec7ee72757f89db8439)
without launching PowerShell. Both `#` and `<# ... #>` comments count.
Here-string data and ordinary multiline strings do not. The parser treats
[PowerShell quote characters](https://learn.microsoft.com/en-us/powershell/scripting/lang-spec/chapter-02#2352-string-literals)
within each single or double quote class as equivalent, including mixed
straight and curly delimiters. Diagnostics use original byte offsets.
A syntax error can
prevent a finding. When the grammar requires a statement in a comment-only
file, the rule accepts the recovered comments only if they account for all
non-whitespace bytes. A tab before the opening newline of an expandable
here-string triggers a retry on parse failure with equal-length spaces in
that gap. Recheck both exceptions against the PowerShell parser on grammar
updates. This is not general PowerShell syntax validation or YAML rule support.
