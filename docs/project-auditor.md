# What Lintpile can learn from Unity Project Auditor

**Prioritize work by where it runs.** A call reachable from an update method deserves inspection. Its presence alone cannot establish how often it executes. The best first experiment is a repeated warning inside a per-frame loop, with explicit controls for guards, deferred execution and build configuration.

See also [Microsoft's Unity analyzers and media pipelines](media-pipelines.md) for compiler-assisted checks and ways to apply them outside games.

## Evidence and scope

I inspected [Unity Project Auditor 3.2.0](https://docs.unity3d.com/Packages/com.unity.project-auditor@3.2/manual/index.html) from Unity's package registry, verified the archive against its published checksum and compared the seven linked implementation and manual files with the [3.2.0 mirror](https://github.com/needle-mirror/com.unity.project-auditor/blob/18c188444efdbfc16a75e10c6e6440b8c08d2913/package.json). The mirror links below pin the source. The [legacy repository](https://github.com/Unity-Technologies/ProjectAuditor) is unsupported. Unity 6.4 and later include an integrated version. This review covers the package. It uses original examples and a Lintpile experiment, with no Unity code, rule database or assets redistributed.

Project Auditor inspects compiled code and imported assets. Its [code view](https://github.com/needle-mirror/com.unity.project-auditor/blob/18c188444efdbfc16a75e10c6e6440b8c08d2913/Documentation~/code-view-reference.md#L15-L33) uses caller information to prioritize findings and documents limits around virtual calls and execution frequency. Lintpile can inspect source without an editor. An unresolved call, missing importer setting or missing build target should lower confidence or leave the check inapplicable.

## Which checks transfer

| Unity evidence | Lintpile application | Decision |
| --- | --- | --- |
| [Logging calls](https://github.com/needle-mirror/com.unity.project-auditor/blob/18c188444efdbfc16a75e10c6e6440b8c08d2913/Editor/InstructionAnalyzers/DebugLogAnalyzer.cs#L69-L108) consider the declaring type and conditional compilation. | Look for repeated logging in update loops. Show the loop, callback, guard and build scope. [Rust stdout](https://doc.rust-lang.org/std/macro.println.html) in a per-record loop is another candidate. A CLI listing requested results is a negative control. | Prototype below. Keep advisory. |
| [Allocations](https://github.com/needle-mirror/com.unity.project-auditor/blob/18c188444efdbfc16a75e10c6e6440b8c08d2913/Editor/InstructionAnalyzers/AllocationAnalyzer.cs#L91-L124) distinguish reference construction, value types and closures. | Start with known expensive operations inside [Unreal ticks](https://dev.epicgames.com/documentation/en-us/unreal-engine/actor-ticking-in-unreal-engine) and [Godot processing callbacks](https://docs.godotengine.org/en/stable/tutorials/scripting/idle_and_physics_processing.html). Check [blocking loads](https://docs.godotengine.org/en/stable/tutorials/io/background_loading.html) and [Unreal streaming alternatives](https://dev.epicgames.com/documentation/en-us/unreal-engine/asynchronous-asset-loading-in-unreal-engine). | Fix callback identification first. Distinguish preloads, cache hits and one-shot transitions. Avoid treating every constructor as a heap allocation. |
| [PAC2001](https://github.com/needle-mirror/com.unity.project-auditor/blob/18c188444efdbfc16a75e10c6e6440b8c08d2913/Editor/InstructionAnalyzers/EmptyMethodAnalyzer.cs#L37-L54) confirms an empty compiled body and a recognized engine callback on a relevant type. | A C# source rule needs inheritance and signature evidence. Empty overrides may implement required interfaces or suppress inherited behavior. | Defer broad empty-method rules. Two empty Lyra ticks were explicit overrides. |
| [PAA1001](https://github.com/needle-mirror/com.unity.project-auditor/blob/18c188444efdbfc16a75e10c6e6440b8c08d2913/Editor/Modules/MeshAnalyzer.cs#L51-L66) checks index width against vertex count. | Measure avoidable raw index bytes in glTF across engines, then check imported output separately. | Technically feasible. Require a material saving and representative data before adding a rule. |
| [Texture settings](https://github.com/needle-mirror/com.unity.project-auditor/blob/18c188444efdbfc16a75e10c6e6440b8c08d2913/Editor/Modules/TextureAnalyzer.cs#L144-L176) and [audio import choices](https://github.com/needle-mirror/com.unity.project-auditor/blob/18c188444efdbfc16a75e10c6e6440b8c08d2913/Editor/Modules/AudioClipAnalyzer.cs#L305-L334) depend on usage, dimensions, runtime size and target. | Compare CPU-readable copies, mipmaps and decompressed audio budgets in versioned importer or build reports. | Wait for trustworthy metadata. A source file's compressed size cannot establish its runtime memory cost. |

## Source experiment

On Windows, Lintpile `2ea2b2d`, ast-grep 0.51.4 and the [pinned samples](../corpus/sources.toml), I selected C# method declarations and C++ function definitions with ast-grep, screened callback names and reviewed suspicious call sites manually. These are source candidates. No engine or project code ran.

- Boss Room had 204 C# files and 31 candidate update methods. The two component lookups occurred in despawn branches. Instantiation was conditional on an action request. Classifying all three as work on every frame would overstate the evidence.
- Lyra had 354 C++ implementation files and 16 candidate ticks. Its damage logger waits for a delay and buffered events, then resets the buffer. A warning in [Orion](https://github.com/tomlooman/ActionRoguelike/blob/42a9f05f678373fddc86346b1470e3147d14ace9/Source/ActionRoguelike/Core/RoguePrimaryGameMode.cpp#L47-L74) can repeat inside the director loop while a table is missing. It is editor-only. A different apparent logging call in Orion was a comment.
- The Godot platformer had ten GDScript files. The load-like site reviewed was a constant preload. It provides a negative control for future scene-loading rules.

### Experimental matcher

To reproduce, use a temporary Lintpile project with `[targets]` set to `unreal = "5.5"` and `[linters.yaml]` set to `use_builtins = false`. Save this rule in the temporary project's rules directory. Run `lintpile check --no-cache --shadow --format agent` on copies of the installed Lyra and Orion C++ implementation files. Keep licensed sources outside the repository. This experiment gates on an explicit Unreal target and does not infer the actual sample engine versions.

```yaml
id: experiment/tick-loop-log
language: Cpp
severity: hint
message: Review whether the same warning can repeat for each item on each tick
rule:
  pattern: UE_LOG($CATEGORY, Warning, $$$ARGS)
  inside:
    kind: for_range_loop
    stopBy:
      kind: lambda_expression
    inside:
      kind: function_definition
      stopBy:
        kind: lambda_expression
      has:
        kind: function_declarator
        has:
          field: declarator
          any:
            - kind: identifier
              regex: "^(Tick|TickComponent)$"
            - kind: qualified_identifier
              has:
                field: name
                kind: identifier
                regex: "^(Tick|TickComponent)$"
lintpile:
  requires:
    unreal: ">=5.0"
  confidence: low
  category: performance
  triggers: ["UE_LOG"]
```

The matcher found one site in 438 implementation files, the editor-only Orion warning. It accepted direct, inline and component callbacks and rejected startup, comments, an unrelated parameter named `Tick`, logging outside a range loop and two nested lambda variants. It also flagged an `if (first)` guard. This unresolved case and the limited sample are reasons to leave it disabled. An immediately invoked lambda could also be missed.

The same controls exposed a problem in the [existing synchronous load rule](../crates/lintpile-unreal/src/cpp/patterns/unreal-cpp.yaml). Test these reduced examples with the built-in rules enabled. The engine should distinguish a parameter from the function name, and deferred work from a direct call.

```cpp
void AProbe::Other(int Tick) { LoadObject<UTexture>(nullptr, TEXT("x")); }
void AProbe::Tick(float dt) {
    auto later = [] { LoadObject<UTexture>(nullptr, TEXT("x")); };
}
```

Both shapes triggered the existing rule in the loop fixtures. Preserve direct qualified and inline positives when correcting it.

## Mesh experiment

I inspected 38 text glTF documents from the Khronos samples, generated tests and Defold examples. Of 52 primitives, eight had 32-bit index accessors. One negative fixture lacked positions. The seven remaining cases were deliberately generated [primitive-mode examples](https://github.com/KhronosGroup/glTF-Asset-Generator/tree/3d99767e9a67fbfe109f0d298c1e8d909bcac9db/Output/Positive/Mesh_PrimitiveMode). Reading their dense scalar buffers at the combined view and accessor offsets gave a highest index of 1,023 across 1,055 indices. A two-byte reduction per index totals **2,110 raw bytes** before alignment, compression or import. These fixtures exercise format support and should keep their chosen widths.

A real check must validate accessor ranges, respect [reserved index values](https://github.com/KhronosGroup/glTF/blob/main/specification/2.0/Specification.adoc#meshes), account for shared storage and skip unsupported layouts. Report estimated savings and retain the original bytes. No universal memory threshold follows from this sample.
