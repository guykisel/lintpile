# Choosing game development analysis work

Prioritize failures that cost a game team a build, a cook, a playtest or a release. Keep the framework general: a small cross-platform file check may save more game development time than an engine-specific rule. Correctness, data loss and safe writes still take precedence. This is a discovery guide, not a list of shipped features. Check the [stack map](tech-stack-coverage.md) and [roadmap](roadmap.md) for current support.

## Where to look first

1. **Prevent expensive failures.** Trace missing inputs through code, build definitions, configuration, asset references and staged packages. Start with [BuildGraph](https://github.com/guykisel/lintpile/issues/119), [Unreal package references](https://github.com/guykisel/lintpile/issues/120), [Unity identities](https://github.com/guykisel/lintpile/issues/129), [Godot exports](https://github.com/guykisel/lintpile/issues/134) and [save compatibility](https://github.com/guykisel/lintpile/issues/62).
2. **Make the result trustworthy.** Check the selected snapshot, target and coverage. Compare the analyzer with engine output and test [verification claims](analysis-assurance.md) independently of edit safety. A clean but incomplete result is not evidence that the game can ship.
3. **Review content quality and cost.** Ask artists about texture imports, redundant bundles and shader variants, localization teams about missing [font fallback](https://github.com/guykisel/lintpile/issues/229), and audio teams about missing [bank media](https://github.com/guykisel/lintpile/issues/230). Compare against actual platform and locale requirements, not universal budgets.
4. **Expand general coverage where it transfers.** Prefer a concrete game tool, CI job or delivery failure over a language popularity ranking. Reuse a specialist parser or consumer report before implementing another validator.

## Check a loose asset ZIP before shipping

For a localization or art pack, compare the **final** ZIP to a separate, reviewed policy per target. Do not generate approval from the staging directory, export filters or archive itself. For example, save this as `base.toml`:

```toml
target = "windows-base"
required = ["Game/base.txt"]
optional = ["Game/logo.png"]
```

Run the [standalone check](../scripts/verify_release_inventory.py) with Python 3.11 or newer. Supply the intended target and lowercase SHA-256 from the trusted packaging job. Keep the file immutable and publish only the same digest. Do not compute the expected digest from whatever file happens to be present at verification time.

```sh
python scripts/verify_release_inventory.py base.toml build.zip --target windows-base --sha256 "$BUILD_SHA256"
```

Only exit **0** approves paths. A missing required path or any unlisted file gives **1**, even if counts agree. For example, `Game/bonus.txt` fails here but can be optional in a separately reviewed deluxe policy. Exit **2** means unverified, including the wrong digest, an invalid policy or an unsupported archive. Treat any other failure as unverified too. Logs give counts, not filenames.

- Use exactly the three keys above, at least one required file and disjoint lists of literal, case-sensitive paths. No globs. Use `/` and ASCII letters, digits, `_`, `-` and interior dots, up to 255 characters per path. Avoid device names, duplicate entries, case aliases and file/directory collisions.
- Use stored or deflated files with `.txt`, `.json`, `.csv`, `.png`, `.jpg`, `.wav` or `.ogg` extensions. Only parent directory records are allowed. Limit the pack to 10,000 entries and 512 MiB expanded. Use trusted build outputs, not hostile ZIPs.
- This checks the ZIP inventory as read by Python and tests member CRCs without extracting. It does not inspect asset semantics, detect disguised containers or approve file contents. For opaque bundles use a separate engine inventory tied to the final artifact. This script is not part of `lintpile check`.

## Candidate surfaces

Look across the boundary where a producer and consumer disagree. The [discovery issue](https://github.com/guykisel/lintpile/issues/231) groups the longer list and related experiments. A format here is a lead, not a commitment to a new pack.

| Surface | Inputs to consider | First comparison |
| --- | --- | --- |
| Engine and gameplay | C/C++, C#, reflection, Blueprints, Niagara metadata, AngelScript, Verse, GDScript, GML, Lua, Luau and Roblox mappings | Declared callback or resource identity versus the host's actual registration and target |
| Shaders and art tools | HLSL, GLSL, WGSL, ShaderLab, Shader Graph, `.usf`, `.ush`, Blender Python, Maya MEL and Houdini VEX | Resolved include graph, permutation or exported paths versus a working platform |
| Tools and automation | Python, PowerShell, Batch/CMD, Bash, JS/TS, Rust, Go, Ruby, Dart, Zig, assembly, CUDA and embedded DSLs | Interpreter, working directory and generated outputs available on the worker versus locally |
| Build and dependencies | [CMake presets](https://github.com/guykisel/lintpile/issues/209), [MSBuild](https://github.com/guykisel/lintpile/issues/210), NuGet, F#, Bazel/Starlark, Meson, Ninja, FASTBuild, lockfiles | Effective import, preset and dependency selection on a clean checkout versus local overrides |
| Mobile and desktop | Java/Kotlin, Gradle, Android manifests, resources and ProGuard, Swift/Objective-C, Apple plists, entitlements and xcconfig | Merged settings, selected native plugin and runtime path versus package contents |
| Configuration and CI | JSON/JSON5/JSONC, YAML, TOML, XML, INI, HOCON, `.env`, launch profiles, Actions, TeamCity, Jenkins, Horde, GitLab, Azure, Docker, Compose, Terraform, Kubernetes and Helm | Effective values, selected steps, artifact transfers and build context versus declarations |
| Data and live operations | Protobuf, FlatBuffers, Cap'n Proto, Avro, Thrift, OpenAPI, GraphQL, JSON Schema, SQL migrations, CSV/TSV, localization catalogs, saves and network messages | Stable fields, order, placeholders and reader compatibility versus a supported released version |
| Content and delivery | PNG, JPEG, WebP, DDS, KTX2, EXR, TGA, WAV, FLAC, Ogg, sound banks, TTF/OTF/WOFF, glTF/GLB, USD, FBX, ZIP/TAR, game containers, PE/ELF/Mach-O, PDB/dSYM and symbol maps | Source metadata versus imported, staged and deployed inventories; compare symbol identities with the shipped build |

**Check properties independently of format.** Review GUIDs and sidecars, reserved names, case collisions, Unicode normalization and invisible characters, component and staged lengths, permissions, executable bits, symlinks, encoding, BOM and line endings. Compare extension with signature, declared size with available bytes, generated content with its producer, and tracked files with ignored, sparse, virtualized or LFS content. An index pointer can be correct while a packaged pointer is a defect. Likewise [Git and editor policies](https://github.com/guykisel/lintpile/issues/208) may intentionally produce LF in the index and CRLF in a checkout. Test the representation the consumer actually reads.

## What belongs beyond checks and fixes?

Consider a read-only capability when it answers a real project question using facts that checks already need. First try existing context, rule explanations, diagnostics, baselines and reports. The following are evaluation questions, not new CLI commands.

| Question | Useful result | Boundary |
| --- | --- | --- |
| What exists and what was analyzed? | Inventory of project roots, engines, packs, eligible and skipped inputs | Distinguish discovery, parsing, analysis and enforcement |
| How is it connected? | Structural search or a reference chain from a shipped map through a material to a texture | Show edge kind, source location, target and evidence age. A second independent root may still include the texture |
| What changes if I remove it? | [Potentially affected consumers](change-risks-and-search.md) including unchanged ones and relevant tests | Reachability is not proof of a rebuild, a crash or a required test run |
| Is this target ready? | Separate confirmed failures, unknown inputs, remaining engine checks and recommended actions | Static preflight is not a successful build, cook, launch or certification |
| What is getting better or worse? | Comparable inventory, budgets, unique regressions, suppression and coverage trends | Do not infer quality from raw counts or compare incompatible targets |
| What can I safely change? | Explain the condition, show a verified edit or explain why it was withheld | Keep execution of trusted consumer tests explicit and separate from ordinary checks |

For example, [explain a valid inclusion](https://github.com/guykisel/lintpile/issues/228) even when no rule fires. Compare that answer with an engine reference viewer before adding a new interface. Prefer importing versioned evidence to owning a compiler, editor, asset database, CI scheduler or project tracker. Require measured need before adding a persistent index or query language. Keep unsupported cases visible and untrusted project code inert.
