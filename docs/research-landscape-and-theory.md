# Static Analysis Research Landscape, Mathematical Foundations & Multi-Engine Blueprint

This document synthesizes industry prior art, academic research, mathematical/CS theory, AAA-scale performance engineering, and game-engine domain pitfalls into a concrete technical blueprint for **`vetkit`**.

---

## 1. Severity Philosophy: Hard Errors vs. Advisory Smells with Agent Hints

Not every static analysis finding should break a build. Mixing deterministic correctness bugs with heuristic code smells under the same hard-failure gate causes alert fatigue and causes teams to disable linters altogether.

`vetkit` separates three orthogonal axes on every rule:

| Axis | Values | Purpose |
|---|---|---|
| **`category`** | `correctness`, `security`, `hygiene`, `architecture`, `performance`, `smell` | Semantic class of the finding (enables `--fail-on-category correctness,security`) |
| **`severity`** | `error`, `warning`, `info`, `hint` | Default impact level (overridable per rule in `vetkit.toml`) |
| **`confidence`** | `high`, `medium`, `low` | Signal precision (lets CI gate on `high`, while agents inspect `medium`/`low`) |

**Default policy**:
- **Hard failures (`error`, `high` confidence)**: Broken cook/asset references, missing `UPROPERTY` GC hazards, missing Unity scripts / duplicate `.meta` GUIDs, Trojan Source BiDi attacks, circular crate/assembly dependencies, layer inversions, AI truncation comments (`... existing code ...`), hardcoded machine paths, broken symlinks.
- **Advisory (`warning` / `info` / `hint` + structured agent `Hint`)**: Heuristic code smells & AI smells (cognitive complexity hotspots, copy-paste clone clusters, broad exception handlers, leftover `console.log`, over-defensive boilerplate). These never hard-block CI by default, emit rich structured `hint.steps` in `--format agent`, and let teams or coding agents triage/refactor them deliberately — or opt into promoting any rule to `error` in `vetkit.toml`.

---

## 2. Mathematical & Computer Science Theory Foundations

Building a linter framework on solid theoretical primitives avoids brittle regex hacks and unlocks analyses that are impossible with ad-hoc pattern matching.

### 2.1 Formal Languages, Automata & Linear-Time Pre-Filtering
- **Aho-Corasick Automaton** ($O(N + M + Z)$): Compiles hundreds or thousands of literal rule trigger keywords into a single deterministic finite automaton (trie + failure links) and scans a file in **one linear byte pass**, bypassing expensive AST parsing on files that cannot match any active rule.
- **Linear-Time Regular Automata (Thompson NFA / `regex-automata`)**: Guarantees $O(N)$ worst-case matching with zero catastrophic backtracking (ReDoS), critical when scanning untrusted or machine-generated multi-megabyte files.
- **SIMD Byte Scanning (`memchr`) & Trigram Inverted Indexes**: Rapidly locate candidate offsets or candidate workspace files across 100k+ file monorepos before deeper inspection.

### 2.2 Trees, Concrete Syntax Trees & Structural Matching
- **Lossless CSTs (`tree-sitter`)**: Preserves whitespace, comments, and exact byte spans with strong error recovery on partially valid code. Supports structural tree queries (`inside`, `has`, `follows`, `precedes`, relational constraints) rather than brittle line regexes.

### 2.3 Term Rewriting Systems (TRS) & Autofix Convergence
Every autofix pass is a **term rewriting system** $(T, \to)$. Two foundational TRS properties govern autofix safety:
- **Termination (Noetherianity)**: Every sequence of rewrites ends in finite steps.
- **Confluence (Church-Rosser / Newman's Lemma)**: Independent overlapping or cascading rules yield a unique normal form regardless of application order.

Because independent user-authored rules are *not* globally confluent in general (Rule A can create a trigger for Rule B, or toggle back and forth), `vetkit` enforces practical TRS safety via:
1. **Deterministic conflict resolution**: Sort edits by `(start, end)` and drop overlapping spans within a single pass.
2. **Bounded convergence loop (Ruff pattern)**: Iterate up to `MAX_FIX_PASSES` with `blake3` state-hash cycle detection to catch oscillation immediately.
3. **Formal & property verification**: `proptest` idempotence invariants (`fix(fix(x)) == fix(x)`) + `#[cfg(kani)]` bounded model checking proofs for the splice engine.

### 2.4 Graph & Network Theory for Architecture & Build-Time Analysis
Representing crates, C++ headers (`#include`), Unreal `.Build.cs` / `.uasset` references, Unity `.asmdef`s, and SCIP symbol graphs as directed graphs $G = (V, E)$ unlocks rigorous architectural diagnostics:

| Algorithm / Metric | Formula / Complexity | What It Catches |
|---|---|---|
| **Tarjan's SCC** | $O(\|V\| + \|E\|)$ | Circular dependencies across crates, `.Build.cs`, `.asmdef`, GDScript `class_name`, and `.uasset` hard references. |
| **Lakos $CCD$ & $NCCD$** *(Large-Scale C++)* | $CD(v) = \|Reach(v)\|$, $CCD = \sum CD(v)$, $NCCD = \frac{CCD}{CCD_{\text{balanced tree}}}$ | Physical coupling & **C++/Unreal build-time explosions**. $NCCD > 1.0$ flags cascading header/module bloat before compile times double. |
| **Robert C. Martin Package Metrics** | $I = \frac{C_e}{C_a + C_e}$, $D = \|A + I - 1\|$ | **Stable Dependencies Principle violations** — flags stable foundation modules ($I \approx 0$) depending on volatile leaf modules ($I \approx 1$). |
| **Betweenness Centrality / Hub Score** | Brandes' algorithm | Identifies architectural **"God Modules"** and choke points whose edits force workspace-wide rebuilds or recooks. |
| **Louvain / Leiden Community Detection** | Modularity $Q$ optimization | Detects **architectural drift** when actual symbol-call clusters diverge from declared module/directory boundaries. |
| **Transitive Reachability Weight** | Weighted BFS/DFS over `.uasset` sizes | **Unreal Hard-Reference Memory Budget** — computes total resident MB pulled in synchronously by a Blueprint/CDO's hard-reference subgraph. |

### 2.5 Complexity & Information Theory
- **Cognitive Complexity** *(G. Ann Campbell / SonarSource, 2018)*: Unlike McCabe Cyclomatic Complexity ($M = E - N + 2P$), which counts test paths and treats flat `switch` statements as complex, Cognitive Complexity weights **nesting depth** and breaks in linear reading flow — directly correlating with human and LLM comprehension errors.
- **Shannon Entropy** ($H(X) = -\sum p_i \log_2 p_i$): Combined with structural AST context (variable/key name matching `secret|token|key|password`), detects leaked API keys and credentials with far fewer false positives than regexes alone.

### 2.6 Fuzzy Matching & Clone Detection (Countering AI Copy-Paste Bloat)
Empirical studies (2024–2026) show AI coding assistants dramatically increase copy-paste code clones. Three mathematical techniques scale across massive repos:
- **Winnowing** *(Schleimer, Wilkerson & Aiken, SIGMOD 2003)*: Local rolling-hash fingerprinting over normalized token streams; guarantees detection of any verbatim/renamed clone (Type-1 & Type-2) above window length $w$ in linear time.
- **MinHash + Locality-Sensitive Hashing (LSH)**: Approximates Jaccard similarity $J(A, B)$ across millions of function bodies in near-linear time.
- **DECKARD** *(Jiang et al., ICSE 2007)*: Maps AST subtrees into numerical characteristic vectors in $\mathbb{R}^n$ and clusters them with Euclidean LSH — catches **Type-3 structural near-clones** (renamed variables, minor reordered/inserted statements) across polyglot codebases.

### 2.7 Dataflow, Abstract Interpretation & When to Use SCIP
Full inter-procedural abstract interpretation (Cousot & Cousot) and whole-program C++/C# type inference are compiler-scale problems. `vetkit`'s pragmatic boundary:
- **Intra-procedural syntactic/CFG checks**: Handled natively over `tree-sitter` CSTs (fast, zero build-system setup, works on partial/broken files).
- **Cross-file semantic & type-aware checks**: Ingest **SCIP** (`index.scip` from `scip-clang`, `rust-analyzer`, `scip-dotnet`, `scip-python`, `scip-typescript`) so `vetkit` gets exact compiler-grade call/reference/inheritance graphs without re-implementing 8 compilers.

---

## 3. AAA-Scale Performance Architecture (100k+ Files, Multi-GB Unreal Repos)

To stay sub-second on incremental runs and fast on full CI sweeps of AAA repositories (e.g., Unreal Engine + Lyra + game content), `vetkit` follows a **5-stage work-elimination funnel**:

```mermaid
flowchart TD
    S1["1. VCS & Ignore Scope (--changed / p4 opened / .gitignore)"] --> S2["2. Stat & Header-Only I/O (skip full read on multi-GB binaries; read .uasset summary header only)"]
    S2 --> S3["3. Content-Addressed Cache (blake3(bytes + config + version) -> skip unchanged files)"]
    S3 --> S4["4. Aho-Corasick / Extension Pre-Filter (skip tree-sitter parse if no rule trigger exists)"]
    S4 --> S5["5. Single-Pass Shared Substrate + Rayon Work-Stealing + Optional Salsa Daemon"]
```

Key engineering upgrades to implement as `vetkit` scales to AAA projects:
1. **Never load huge binary files blindly**: Before `fs::read`, check `metadata.size`. For files above a text threshold (e.g., `> 4 MiB`), skip full buffer reads for text linters and hand binary linters (`.uasset`, `.umap`, `.pak`) a **bounded streaming/header reader** (reading only `FPackageFileSummary` + `NameMap`/`ImportMap`/`ExportMap` instead of gigabytes of bulk texture/mesh data).
2. **Content-addressed local disk cache** (`blake3` key = file content hash + active rule config hash + `vetkit` binary version, stored in `redb`/SQLite outside OneDrive): Makes repeat full-repo runs skip 99%+ of unchanged files in tens of milliseconds (same technique as Ruff & Turborepo).
3. **Rule-driven Aho-Corasick pre-filter**: Automatically extract required literal tokens from YAML rules (`dbg!`, `unimplemented`, `breakpoint`, `NotImplementedException`, `set -x`, etc.) and build one workspace-wide Aho-Corasick automaton per language. If a `.cpp` file contains none of the required triggers for active C++ rules, **skip `tree-sitter` parsing completely**.
4. **Zero-allocation hot paths & pre-compiled `GlobSet`s**: Compile all `vetkit.toml` boundary/import globs once at `Linter` construction time (not per-file).
5. **Autonomous profiling loop**: Continuously validate against `corpus/manifest.toml` (including Unreal Lyra) using `--trace-perf` + `vetkit trace-summary --format json`.

---

## 4. Code Smells & AI-Generated Code Smells (2024–2026 Empirical Research)

Large-scale longitudinal studies of hundreds of millions of lines of production code (e.g., GitClear 2024–2026 analyses and academic LLM code-quality studies) identify a clear **"Maintainability Gap"** introduced by AI coding assistants:
- **Short-term code churn** (code reverted or rewritten within 2 weeks) roughly doubled as AI adoption scaled.
- **Copy-pasted/cloned blocks exceeded refactored ("moved") code** for the first time in Git history, alongside a ~70% drop in refactoring activity.
- **Error-masking ("obfuscation") spiked**: AI assistants optimize for making immediate tests pass, frequently emitting broad `catch`/`except` blocks, silent fallbacks (`return None`/`return []`), and placeholder stubs that mask root failures.

### High-Value Multi-Language Smell Catalog for `vetkit`

| Rule Family | Languages | Default Severity | Confidence | Technique |
|---|---|---|---|---|
| **AI truncation/omission comments** (`... existing code ...`) | Universal (all text/code, incl. PowerShell & AngelScript) | `error` | `high` | Native comment scanner *(implemented)* |
| **Unfinished stubs** (`todo!`, `unimplemented!`, UE `unimplemented()`, `NotImplementedError`, `NotImplementedException`, Lua `error("TODO")`) | Rust, C++/UE, C#, Python, Lua | `warning` | `high` | YAML AST *(implemented)* |
| **Silent error swallowing** (empty `catch`, `except: pass`, broad catch returning default) | C++, C#, TS/JS, Python, PowerShell, Rust (`let _ = res`) | `warning` | `medium–high` | YAML AST *(partially implemented)* |
| **Debug leftovers** (`dbg!`, `breakpoint()`, `debugger;`, `set -x`, `console.log`, `UE_LOG` temp spam) | Rust, Python, TS/JS, Bash, C++/UE | `warning` / `info` | `high` | YAML AST + safe autofix *(implemented)* |
| **Copy-paste near-clones** (Type-2/Type-3 duplicate functions/blocks) | Polyglot (all tree-sitter langs) | `warning` + agent hint | `medium` | Winnowing / DECKARD AST vectors *(planned)* |
| **Cognitive complexity hotspots** | Polyglot (tree-sitter CST walker) | `warning` + agent hint | `high` | Native CST nesting calculator *(planned)* |
| **God classes, oversized files & overly complex configs** (high method/field count, LCOM4 cohesion > 1, excessive file LOC, deeply nested/monolithic JSON/YAML/TOML/INI settings) | Polyglot + config formats | `warning` / `hint` + agent hint | `medium–high` | CST class/file metrics + config depth/key-count parser *(planned)* |
| **Stringly-typed branching** (repeated raw string comparisons on the same variable instead of `enum` / `FName` / `FGameplayTag` / constants) | C++, C#, Python, Rust, TS/JS, Lua | `warning` / `hint` + agent hint | `medium` | Structural AST `if`/`elif`/`switch` branch analyzer *(planned)* |
| **Non-idiomatic patterns (EAFP vs. LBYL & double lookups)** (`if k in d: d[k]`, `os.path.exists` + `open`, C# `ContainsKey` + `[]`, Rust `contains_key` + `[]`, C++ `find` + `[]`) | Python, C#, Rust, C++, TS/JS | `hint` / `warning` | `high` | Pure structural YAML AST *(Python & C# implemented!)* |
| **Tautological & test-gaming smells** (tautological assertions `assert_eq!(x, x)` / `assert x == x` / `assert True` / `expect(x).toBe(x)` / `Assert.Equal(x, x)`, empty tests, unconditional skip without ticket, swallowing errors in tests) | Rust, Python, TS/JS, C#, C++ | `warning` + agent hint | `high` | Pure structural YAML AST (`$X == $X` metavariable equality!) |
| **Hardcoded secrets & local endpoints** | Universal | `error` / `warning` | `medium–high` | Shannon entropy + AST key context *(planned)* |

---

## 5. File, Encoding & Repository Hygiene Problems

Beyond the 9 rules already implemented in `vetkit-files`, high-leverage cross-platform & security hygiene rules with minimal OSS unified coverage include:
1. **Trojan Source BiDi spoofing (CVE-2021-42574)**: Detect Unicode Bidirectional override/isolate control characters (`U+202A–U+202E`, `U+2066–U+2069`, `U+061C`, `U+200E`, `U+200F`) in source files; configurable allowance inside localized string literals.
2. **Invisible & Homoglyph characters**: Zero-width spaces (`U+200B`, `U+FEFF` mid-file), non-breaking spaces in indentation, NFC/NFD normalization mismatches in filenames (notorious macOS ↔ Linux/Windows Git/Perforce bug!).
3. **Merge conflict markers**: Leftover `<<<<<<<`, `=======`, `>>>>>>>` markers in any text/config/scene file (`.unity`, `.tscn`, `.ini`, `.uplugin`, code).
4. **Executable bit drift**: Flag executable mode set on non-script files (`.cpp`, `.h`, `.cs`, `.uasset`, `.png`, `.json`) or missing `+x` on `#!/usr/bin/env` scripts.
5. **Structured config hazards**: Duplicate keys in JSON/YAML/TOML, YAML 1.1 unquoted "Norway problem" booleans (`no`, `off`, `on`), `.gitattributes` / Perforce typemap missing rules for large binary extensions (`.uasset`, `.umap`, `.fbx`, `.wav`, `.psd`).
6. **Engine-aware path length budgets**: Configurable path limits (e.g., Unreal's strict ~160-character cooked path budget on Windows vs standard 260-char `MAX_PATH`).

---

## 6. Architecture Problems (Under-Covered in OSS)

`vetkit-arch` already enforces Cargo crate layer boundaries, Tarjan SCC cycle detection, and scoped forbidden API imports. High-leverage next capabilities:
1. **Polyglot import-graph extractors**: Extend `vetkit-arch` beyond `Cargo.toml` to extract dependency graphs from:
   - **C/C++ & Unreal**: `#include "..."` headers + `.Build.cs` (`PublicDependencyModuleNames` / `PrivateDependencyModuleNames`) + `.uplugin` (`Plugins`)
   - **Unity C#**: `.asmdef` JSON assembly reference graphs
   - **Godot**: `.gd` `preload()` / `class_name` + `.tscn` `ext_resource` graphs
   - **TypeScript/JS & Python**: `import` / `from ... import` module graphs
   - **SCIP**: Exact compiler-resolved symbol dependency graphs
2. **Lakos $NCCD$ & Header Fan-Out Budget**: Compute physical component dependency metrics ($CD$, $CCD$, $NCCD$) for C++/Unreal modules and flag headers whose transitive include count crosses a threshold (massive AAA build-time saver!).
3. **Martin's Instability ($I$) & Stable Dependencies Principle**: Warn when a low-instability core module depends on a high-instability leaf module.
4. **Runtime vs. Editor / Shipping vs. Dev Boundary Enforcement**: First-class presets forbidding `Runtime` / `Shipping` modules from depending on `Editor`, `Developer`, or `Test` modules (shared pain point across Unreal, Unity, and Godot!).
5. **Private/Internal API Bypass**: Forbid importing `Private/` or `internal/` paths from outside the owning module.

---

## 7. Multi-Engine Game Development Pain Points (High Value, Limited OSS Coverage)

### 7.1 Unreal Engine (UE 4.27 → UE 5.7+)
- **Incremental Cook Safety (UE 5.4+ Zen Cooker)**:
  - Raw `UObject*` members in `UCLASS`/`USTRUCT` that blind the cooker's package dependency graph (enforce `TObjectPtr<T>` on UE `>=5.0` and `UPROPERTY()`).
  - Hardcoded `"/Game/..."` package path string literals bypassing `TSoftObjectPtr<T>` / `FSoftClassPath` (causes incremental cook to omit referenced assets).
  - Non-deterministic patterns in `Serialize()`, `PostLoad()`, `PreSave()` (wall-clock time, unseeded RNG, mutable static state, `WITH_EDITOR` state leaking into cooked properties).
  - Missing plugin cook-safety declarations or Editor-only module leaks into Runtime `.Build.cs`.
- **`.uasset` / `.umap` Pure-Rust Static Package Analyzer** *(header-only, zero Unreal Editor boot)*:
  - **Hard-reference graph & CDO memory bloat**: Parse `FPackageFileSummary`, `NameMap`, `ImportMap`, `ExportMap` to build the asset dependency DAG, detect circular asset hard references, and flag Blueprints/CDOs pulling in excessive transitive asset weight.
  - **Unfixed `ObjectRedirector`s**, broken/missing imports, Editor-only assets referenced by cooked maps, stale engine/custom versions, asset naming conventions (`BP_`, `M_`, `MI_`, `T_`, `SM_`, `SK_`).
- **Unreal C++ & GC Pitfalls** *(carefully avoiding classic false positives!)*:
  - **Member vs. Stack distinction**: Only require `UPROPERTY()` / `TObjectPtr<T>` on `UCLASS`/`USTRUCT` *member fields* — NOT local stack variables (which live in the thread stack RootSet).
  - **`UPROPERTY(Transient)` misconception**: Warn when `Transient` is used expecting weak reference semantics (`Transient` skips disk serialization but *still* keeps the target alive in GC — recommend `TWeakObjectPtr` when breaking reference cycles).
  - **STL containers of `UObject*`**: Flag `std::vector<UObject*>` / `std::unordered_map<..., UObject*>` which completely hide objects from Unreal GC.
  - **`WITH_EDITOR` vs. `WITH_EDITORONLY_DATA`** mismatches, side effects inside `check()` (compiled out in Shipping builds!), `Cast<>`/`FindObject`/`LoadObject`/allocating containers inside `Tick()`.
- **Unreal-Dialect `.ini` (`vetkit-unreal-ini`)**: Span-preserving parser supporting `+`, `-`, `.`, `!` array operators and `Base → Default → Platform` layer resolution (catches duplicate keys missing `+`, dev/cheat CVar leaks into Shipping configs, broken class redirectors).
- **Unreal BuildGraph XML (`vetkit-buildgraph`)**: `roxmltree` semantic DAG validator for `Agent`/`Node`/`Trigger`/`Option`/`Tag` graphs (undefined tags, unused outputs, dependency cycles).
- **AngelScript (`UnrealEngine-Angelscript`)**: Tree-sitter grammar integration for Tier-1 YAML rules (hot-reload-unsafe globals, missing `UFUNCTION` specifiers, `Tick` smells).

### 7.2 Unity3D (Unity 2021 LTS → Unity 6+)
- **Global `.meta` GUID Index & YAML Scene/Prefab Validation** *(huge pain point, sparse fast OSS CLI tools)*:
  - Build a workspace-wide `GUID -> Asset/Script` map from all `.meta` files, then stream-scan `.unity`, `.prefab`, and `.asset` YAML files to catch:
    - **Missing Script references** (`m_Script` pointing to an absent GUID, accounting for `.asmdef`/`.dll` `fileID` hashing rules!)
    - **Orphaned `.meta` files** (no companion asset) and **assets missing `.meta` files** (causes Unity to regenerate random GUIDs on every teammate's machine!)
    - **Duplicate GUIDs** across `.meta` files (catastrophic silent project corruption)
    - **`[SerializeReference]` polymorphic type-string drift** (class/namespace renamed without `[MovedFrom]` attribute → silently deserializes as `null`!)
    - Prefab Variant override awareness to avoid false positives on overridden child components.
- **Assembly Definitions (`.asmdef`)**: Circular references, Runtime assemblies referencing Editor-only assemblies, missing `noEngineReferences` on pure-C# domain assemblies.
- **Unity C# Hot-Path & Lifecycle Smells** (Tier-1 YAML / AST):
  - `GetComponent`, `GameObject.Find`, `FindObjectOfType`, LINQ, boxing, or string concatenation inside `Update`/`FixedUpdate`/`LateUpdate`
  - `.tag == "..."` instead of `CompareTag("...")` (allocates string every call)
  - `renderer.material` instead of `sharedMaterial` (silently leaks instanced GPU materials!)
  - String-based `SendMessage`, `Invoke("...")`, `StartCoroutine("...")`
  - `async void` in `MonoBehaviour` (unobserved exceptions)
  - `Camera.main` *(version-gated to Unity `<2020.2` where it wasn't cached!)*

### 7.3 Godot (Godot 3.x → 4.x+)
- **Cross-File `.tscn` / `.tres` ↔ `.gd` Validation** *(rare in OSS!)*:
  - Parse text-based `.tscn`/`.tres` scene trees, `ext_resource` (`res://` & `uid://`), and `[connection]` blocks:
    - Catch **broken `ext_resource` paths & mismatched `uid://` references**
    - Catch **broken `[connection]` signal targets** (method renamed/deleted in `.gd`) while preventing false "unused method" warnings on active signal handlers!
    - Validate `$NodePath` / `get_node("...")` literals against attached scene trees where determinable.
- **GDScript Static Analysis**:
  - Detect **`class_name` circular dependencies** (can deadlock Godot's parser/type-checker!)
  - Flag untyped variables/parameters in hot `_process` / `_physics_process` (major Godot 4 performance cliff)
  - Flag per-frame `get_node()`/`$Path` calls that should be `@onready`
  - Version-gated Godot 3 → 4 migration hazards (`yield` vs `await`, `onready` vs `@onready`).

### 7.4 Additional Languages & Cross-Cutting Game/Studio Rule Sets
- **Shaders (HLSL / GLSL / WGSL / Metal MSL / Unreal `.usf`/`.ush`)**: Portability checks, uninitialized `out` parameters, `pow(negative, ...)`, non-uniform divergent texture sampling, mobile precision (`half`/`float`) hints. *(Note: must handle engine `#include` / shader-def permutation macros gracefully with error-tolerant parsing.)*
- **Build, CI & Schema DSLs**: **Unreal BuildGraph XML**, **Groovy (Jenkinsfiles / Gradle)**, **CMake**, **MSBuild** (`.csproj`/`.vcxproj`/`Directory.Build.props`), **Starlark/Bazel/Buck2**, **GitHub Actions/GitLab CI** (unpinned action SHAs, injection risks), **Protobuf/FlatBuffers/OpenAPI** (breaking wire-format evolution), **Verse** (UEFN), **Luau** (Roblox), and **full PowerShell AST (`tree-sitter-powershell`)**.
- **Localization (L10n) & Cert Safety**: Unlocalized UI strings (`FText::FromString` vs `LOCTEXT`), format-placeholder mismatches across `.po`/`.csv`/`.json` locales (`{0}`, `{PlayerName}`, `%s`), duplicate/orphaned keys.
- **Multiplayer, Netcode & Determinism**: Unbounded `Server` RPC array/string payloads (DoS risk), non-deterministic hash-map iteration / unseeded RNG / wall-clock access inside designated `simulation/**` rollback/lockstep modules.
- **Zero-Editor-Boot Binary Asset Budgets**: Header-only pure-Rust checks on PNG/TGA/DDS/EXR (POT dimensions, max resolution), WAV/OGG (sample rate/channels), and glTF/OBJ (triangle/bone/LOD budgets).
- **C++ Unity/Jumbo-Build Hazards & AI Agent Security**: Static symbol collisions / leaked `#define` macros across Unity-blob `.cpp` files, `using namespace` in `.h`, monolithic `"Engine.h"` includes, and invisible Unicode Tag prompt-injection characters (`U+E0000–U+E007F`).
- **Bevy (Rust) & Custom C++ Engines**: Bevy hot-system `.clone()` / `Query::single()` hints; engine-agnostic C++ Lakos $NCCD$ `#include` analysis and data-table schema validation.

---

## 8. Configurability & Extensibility for Language, Stack & Engine Versions

Game studios frequently target specific **language versions** (C++17 vs C++20, Python 3.9 vs 3.12, C# 10 vs 12), **engine versions** (UE 5.4 vs 5.7, Unity 2022 LTS vs Unity 6, Godot 4.3), and **custom engine forks**. `vetkit` models all of these uniformly via a **`[targets]` version matrix**:

```toml
# Example future vetkit.toml for a customized Unreal 5.5 + Python 3.12 studio project
extends = [
  "preset:files-strict",
  "preset:ai-smells-advisory",
  "preset:unreal-5.5",
  "./config/studio-overrides.toml",
]

[targets]
# Language & runtime version targets (evaluated against rule `requires:` semver predicates)
cpp = "20"
csharp = "12.0"
python = "3.12"
rust = "1.85"
typescript = "5.5"
# Engine / framework versions
unreal = "5.5.0"

[engine.unreal.aliases]
# Studio-fork macro & base-class extensions so rules understand custom engine wrappers
property_macros = ["UPROPERTY", "STUDIO_PROPERTY"]
uobject_bases = ["UObject", "UStudioObject"]
runtime_modules_exclude = ["MyStudioTestHarness"]

[policy]
# Gate CI on correctness/security/architecture errors; keep smells advisory with agent hints
fail_on_severity = "error"
fail_on_categories = ["correctness", "security", "architecture", "hygiene"]
min_confidence = "high"
```

### Core Extensibility Mechanisms
1. **Language & Stack Version Predicates (`requires`)**: Any YAML or Rust rule can declare version gates (e.g., `python >= 3.8` for walrus `:=` hints, `cpp >= 20` for `std::span`/concepts, `unreal >= 5.0` for `TObjectPtr`, `unreal >= 5.4` for Incremental Cook, `unity < 2020.2` for `Camera.main`, `godot >= 4.0` for `@onready`).
2. **No-Brittle-Regex Policy**: Structural YAML rules MUST prefer AST combinators (`kind`, `pattern`, `has`, `inside`, `all`/`any`/`not`) over `regex:` — reserving `regex:` strictly for matching inside string literals or identifier naming conventions.
3. **Composable Config Inheritance (`extends`) & Shadow Rollout (`--shadow`)**: Layer built-in presets, studio baselines, and per-plugin overrides, and roll out new rules in telemetry-only `--shadow` mode before enforcing.
4. **Custom Fork Symbol Aliasing**: Engine linters read configurable macro, attribute, base-class, and module-classification lists rather than hardcoding upstream engine names.
5. **Tiered Custom Rules**: Tier 1 (drop-in `.yaml`), Tier 2 (standalone `vetkit-*` Rust crates), Tier 3 (future WASM/WIT sandboxed plugins & `vetkit lsp` editor server).

---

## 9. Testing & Validation Strategy for the Framework and Rules

Beyond unit tests and `ruleid:`/`ok:` fixtures, `vetkit` combines five complementary automated verification methods:
- **Property-Based Testing (`proptest`)**: No-panic on arbitrary bytes/paths, span & UTF-8 boundary validity, autofix idempotence (`fix(fix(x)) == fix(x)`), parallel-vs-sequential determinism, and suppression soundness.
- **Metamorphic Testing**:
  - **Post-fix parse validity**: If a file had 0 `tree-sitter` syntax errors before `vetkit fix`, it MUST have 0 syntax errors after `vetkit fix` (prevents broken YAML rewrites from ever corrupting source code).
  - **Trivia invariance**: Changing LF ↔ CRLF or adding comments must not alter AST/architecture findings.
- **Mutation Testing (`cargo-mutants`)**: Mutates `vetkit`'s own Rust logic (`vetkit-engine`, `vetkit-files`, `vetkit-arch`) against `cargo nextest` to find surviving mutants and weak assertions.
- **Unified Fuzzing & Formal Verification (`bolero` + `Kani`)**: Coverage-guided `libFuzzer` fuzzing on binary/config/suppression parsers and `#[cfg(kani)]` bounded model checking proofs on critical safety kernels (`LineIndex`, edit splicer, `.uasset` header arithmetic).
- **Corpus Regression (`vetkit corpus`)**: Runs `check` + `fix --dry-run` + post-fix parse validity + `--trace-perf` against pinned OSS repos (`ripgrep`, Unreal Lyra, Unity/Godot samples).

---

## 10. Recommended Implementation Roadmap

| Phase | Focus | Key Deliverables |
|---|---|---|
| **Phase 1 (Complete)** | Core Framework + Dogfoodable Linters | `vetkit-core`, `vetkit-vcs` (Git/P4/Lore), `vetkit-output` (Human/Agent/SARIF/JSON/GH), `vetkit-telemetry` (`--trace-perf`, `trace-summary`), `vetkit-engine` (multi-pass convergence, `proptest`, `kani`, `ruleid:`/`ok:` runner), `vetkit-app`, `vetkit-files`, `vetkit-yaml` (8 langs embedded), `vetkit-arch` (`petgraph`), corpus harness. |
| **Phase 2 (Next)** | **AAA Scale + Advisory Policy + Deeper Dogfooded Linters** | 1. Rule `category` & `confidence` + advisory smell defaults (`--fail-on-category`, `extends` presets).<br>2. Content-addressed incremental cache (`blake3` + local DB) + Aho-Corasick pre-filter + streaming size guard for multi-GB binaries.<br>3. File hygiene upgrades: Trojan Source BiDi, merge conflict markers, NFC/NFD normalization, executable-bit drift.<br>4. Smell upgrades: Cognitive Complexity CST rule + Winnowing copy-paste clone detector + test-gaming YAML rules.<br>5. `vetkit-arch` upgrades: Lakos $CCD$/$NCCD$, Martin Instability $I$, and C++/`.Build.cs`/`.asmdef` graph extractors. |
| **Phase 3** | **Unreal Engine Pack (`vetkit-unreal`)** | Engine version profiles (`[engine]`), Unreal-dialect `.ini` parser, BuildGraph XML DAG linter, Unreal C++ GC/Cook rules (`UPROPERTY`/`TObjectPtr`/hardcoded `/Game/` paths), and pure-Rust header-only `.uasset` reference-graph & redirector analyzer (benchmarked on **Lyra**!). |
| **Phase 4** | **Unity3D & Godot Packs (`vetkit-unity`, `vetkit-godot`)** | Unity `.meta` GUID index + missing script / duplicate GUID / `.asmdef` + C# hot-path rules; Godot `.tscn` ↔ `.gd` signal/path/UID cross-checker + `class_name` cycle detection + GDScript typing. |
| **Phase 5** | **Deep Semantic & Ecosystem** | SCIP (`index.scip`) ingestion into `vetkit-arch` & Unreal Cook checks, AngelScript `tree-sitter` grammar, shader (HLSL/WGSL) checks, optional Tracy profiler feature, and WASM plugin host. |
