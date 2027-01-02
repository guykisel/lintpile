# Architecture checks for game projects

The most useful report explains what a change made harder. For example, a UI edit now requires installing the editor on the headless test worker. Show the first new dependency that caused this, the affected target, and the smallest way to restore the boundary. Keep independent questions separate. A low coupling score cannot compensate for a missing shipping library.

## What works today

The [architecture pack](../crates/lintpile-arch/src/lib.rs) checks direct forbidden dependencies, scoped forbidden imports, cycles, normalized cumulative component dependency and dependency stability. The last two are structural indicators. They cannot tell whether a particular feature is easy to change. See the [workspace policy](../lintpile.toml) for working examples.

For build dependencies, [compare recorded reuse with clean builds](build-cache-trials.md) after changing source content, a tool or a profile. This requires an explicit trial, not just the source of a build script.

Turning off `arch/forbidden-import` removes its text requirement even if the policy tables remain. A build trial still needs text if either `arch/invalid-build-trial` or `arch/stale-build-reuse` is on. If both are off, an active import check can still require the same JSON file. `--require-source` and baseline creation also respect independent requirements from the dependency graph and other packs.

The following cases use uncached checks against synthetic Build.cs files. Shared always declares a private dependency on UnrealEd. The policy forbids Game from depending on UnrealEd. Each row replaces the entire Game file. These are extraction probes, not compilable modules. Only architecture results are shown.

| Game declaration | Observed exit and result | Interpretation |
|---|---|---|
| `PrivateDependencyModuleNames.Add("UnrealEd");` | 1, forbidden dependency | Direct policy works |
| `PrivateDependencyModuleNames.Add("Shared");` | 0, no architecture finding | Indirect reachability needs a separate policy |
| `// PrivateDependencyModuleNames.Add("UnrealEd");` | 0, no architecture finding | Comments do not create edges |
| `if (Target.bBuildEditor) PrivateDependencyModuleNames.Add("UnrealEd");` | 1, forbidden dependency | An unconditional ban catches this. A shipping-only ban needs target evaluation |

The [Build.cs reader](../crates/lintpile-unreal/src/inputs/src/build_cs.rs) uses the C# syntax tree, not a search for quoted text. It records the first literal location for each name added with `Add` or `AddRange` on public, private and dynamically loaded module lists. It skips literal inactive `if` and preprocessor branches. Unknown target conditions keep both possibilities. It does not evaluate variables, helpers, string escapes or computed module names. These checks never execute the build script.

`arch/unreal-external-dependency-directory` warns when a module constructor registers a directory as a file input. For example, with `SDK/v2.0/Api.h` in the scan beside `Game.Build.cs`:

```csharp
var sdk = Path.Combine(ModuleDirectory, "SDK");
ExternalDependencies.Add(Path.Combine(sdk, "v2.0")); // directory
ExternalDependencies.Add(Path.Combine(sdk, "LICENSE")); // no directory evidence
```

UnrealBuildTool may invalidate the makefile as if the directory were a deleted file. This need not trigger C++ compilation. Track the files that change the decision. If new files also matter, a manifest only helps if its producer keeps it current.

The check uses direct statements in a `ModuleRules` constructor, simple local aliases and single literal components in `Path.Combine`. The module file itself witnesses `ModuleDirectory`. Other directories need a descendant in the supplied snapshot. Empty, excluded or unpopulated directories and descendants outside a scoped scan can be missed. Use a full check for wider coverage. The check does not probe the host, resolve arbitrary C# bindings, follow helpers or predict which targets run the constructor.

Selecting a module manifest brings in unchanged manifests allowed by workspace filters. In the [scoped cycle regression](../crates/lintpile-cli/tests/regression.rs), editing B closes a cycle with unchanged A. The report names A, counts only B as scanned and omits an unrelated cycle. Git staged checks read both manifests from the index. [Execution](architecture.md#execution) describes the scope and policy inputs.

When a Cargo cycle uses an inherited dependency, the report lists its workspace manifest after the group members. Staging just that manifest can therefore expose the cycle. An inherited edge into or out of the group does not count. Selection works at file granularity: editing another key in the same manifest can also surface the cycle.

Cargo packages, Unity assemblies, Unreal modules and Unreal plugins resolve names in separate graphs. A module dependency cannot close a cycle through a same-named plugin. Direct bans still check unresolved names. The coupling budget counts all four graphs together, without adding edges between them.

Each manifest keeps its own outgoing dependencies. For example, two assemblies called `Client` can each violate a ban on `Editor`. Both declarations report, but a reference *to* `Client` cannot select one of them by name. Cycles use only resolved edges. A Cargo `path` must match a manifest with the expected package name in the snapshot, relative to the declaring manifest or the workspace root for inherited entries. This is a lexical lookup, not Cargo version or feature resolution. Duplicate names within one domain withhold coupling and stability metrics across the workspace.

The graph applies `workspace.max_text_read_bytes` to Cargo, Unity and Unreal manifests, including unchanged inputs. A file exactly at the limit is eligible. A larger file contributes no edges, not even those visible in a valid prefix. Check [source coverage](cli.md) before treating silence as success. A failed read or parse of a required manifest withholds the workspace coupling and stability metrics. This includes syntax errors recovered by the C# parser. Cycles and boundary violations can still report from known edges. A Cargo manifest that cannot be read or parsed blocks implicit workspace lookup through that directory. Incomplete workspace analyses count toward `partial_inventories`, not one gap per manifest. The limit governs text analysis, not Git's temporary snapshot size or the total memory used by a scan.

With a valid [Unity target](architecture.md#project-discovery), the module graph skips `.asmdef` files below folders ending in `~` under the project root's `Assets/` and `Packages/`. [Unity ignores these folders during import](https://docs.unity3d.com/6000.0/Documentation/Manual/SpecialFolders.html#hidden-assets). `Source~/` is ignored, but `Source~Copy/` and `Editor/` are not. Without a Unity target, architecture checks treat assembly definitions as ordinary manifests. This filter does not exclude files from text rules or resolve player-specific assembly constraints.

A nonoptional `workspace = true` entry in `[dependencies]` or `[build-dependencies]` needs both the owning Cargo workspace manifest and its matching `[workspace.dependencies]` key in the scan. If either lookup fails, the dependency inventory is incomplete. Lintpile keeps known edges but does not substitute a package named after the alias. Include the workspace manifest or correct the key before using `--require-source` or saving a baseline.

Coverage still depends on the checkout, filters and parser. Unreal public, private and dynamically loaded names collapse into one set. Unity assembly references are read verbatim without resolving GUIDs. Cargo skips optional dependencies and merges build dependencies with ordinary dependencies. Renames and target tables need resolution. Treat unresolved references and missing inputs as unknowns.

For a [future change review](research/static-analysis.md#compare-two-snapshots), distinguish a newly added edge from an existing violation that moved lines. If the base lacks an intermediate manifest, report the gap before attributing the path to the change.

### Cargo default-run

`arch/cargo-default-run-features` is an experimental hint for a common `cargo run` surprise. Cargo selects the [default binary](https://doc.rust-lang.org/cargo/reference/manifest.html#the-default-run-field), but the binary needs [all its required features](https://doc.rust-lang.org/cargo/reference/cargo-targets.html#the-required-features-field).

```toml
[package]
name = "game-tools"
version = "0.1.0"
default-run = "cook"

[[bin]]
name = "cook"
path = "src/cook.rs"
required-features = ["assets", "editor"]

[features]
default = ["assets"]
assets = []
launch = ["editor"]
editor = ["launch"]
```

The hint points to `"editor"` and links to the selection of `"cook"`. The cycle has no entry from `default`. Adding `"launch"` to `default` reaches both features and clears the hint. If the gate is intentional, consider documenting `cargo run --features editor` or selecting a different default. A gated tool without `default-run` is not flagged.

The check reads one `Cargo.toml` without running Cargo. It needs one matching explicit `[[bin]]` and only reports requirements declared in `[features]`. A dependency requirement cannot trigger a finding or hide a known local blocker. In [dependency feature syntax](https://doc.rust-lang.org/cargo/reference/features.html#dependency-features), `tool/editor` may activate a local `tool` feature, not a local `editor` by name. Neither `dep:tool` nor `tool?/editor` activates local `tool` by itself. The check does not resolve implicit dependency features, workspace feature unification, command-line flags or target files. It does not predict whether a particular build succeeds.

### Target-specific witnesses for native rules

The [conditional graph query](../crates/lintpile-core/src/graph.rs) is an opt-in Rust API. It does not change the CLI's direct bans or evaluate build scripts. Use it when the pack has **resolved occurrences** for the proposed snapshot. The stock union graph loses the activation of parallel declarations, so it is not sufficient input.

Suppose `Game → Shared` is editor-only and `Shared → UnrealEd` is shipping-only. No build takes both edges. Now add `Game → Bridge → Shared` in shipping. Filtering a single shortest path from the union would miss the three-edge violation. `paths_from` checks every occurrence against the same target **before** visiting its destination.

1. Choose stable node identities. Two assemblies can share a display name but not a resolved GUID. Two Cargo build units can share a package and platform but have different host and target features. Include the unit in the node key and the full configuration in the target key.
2. Pass one `Edge` per declaration with its kind and source location. `Guard::ByTarget` needs explicit `true` or `false` for each evaluated configuration. Missing entries mean unknown. Use `Guard::Always` only for unconditional references. Supply `Inventory::Partial` if the scope, identities or required inputs are incomplete.
3. Call `graph.paths_from(&root, &target, include_kind)` once per question. Query `paths.witness(&destination)` for any number of destinations. Use `Coverage::Covered(witness)` for a confirmed route, `Coverage::Missing(())` for proven absence and `Coverage::Unknown` for a gap. A witness contains the first edge and the remaining steps in order. Asking for the root finds a nonempty cycle. Equal-length paths use deterministic node, kind and location ordering.
4. Propagate `paths.inventory()` even when a finding survives. A reachable, included edge with unknown activation makes the search partial. A known witness is then shortest only among proven paths. All unproven destinations return `Unknown`, not `Missing`. Do not report a missing required link from an unknown result.

For one dependency and many possible sources, use `graph.paths_to(&dependency, &target, include_kind)`. It builds a temporary incoming index for this search only. Iterate `paths.reached()` for confirmed sources in node order. `paths.witness(&source)` still gives the original source → dependency steps and sites. Equal-length ties are broken from the dependency end, so the reverse search can choose a different shortest path. Only included unknowns encountered in the search direction affect a complete inventory. The supplied snapshot bounds both queries: a confirmed reference is not proof of loading or rebuilding.

The [two project rules](../crates/lintpile-core/examples/conditional_paths.rs) share a graph. The module rule searches from `Game`; the asset rule searches back from `World`. Run `mise exec -- cargo run -p lintpile-core --example conditional_paths`. Only `studio/menu-load` reports: the hard references reach `World` through `Icon`, the direct soft reference does not count and the editor link is inactive. The [controls](../crates/lintpile-core/tests/conditional_paths.rs) use synthetic evaluated records, not Unity, Cargo or Unreal extraction.

### Compare Unreal package imports (experiment)

Which imports became reachable from a map? Which unchanged maps might refer to an edited asset? Run the [package impact example](../crates/lintpile-unreal/examples/package_impact.rs) on two trusted, stationary copies of the same project's loose `Content` directory. Use complete checkouts with binary files, not Git LFS pointers. Record the two revisions alongside the JSON. For example, in PowerShell:

```powershell
mise exec -- cargo run --locked -p lintpile-unreal --example package_impact -- ../base/Content ../head/Content /Game/Maps/Menu /Game/UI/Icon
```

The first package is the forward root (required in both trees). The second is a change you supply, not a change inferred from file contents. It must exist in at least one tree. A texture edit can leave every import unchanged and still have referencers.

- `added_imports` and `removed_imports` compare direct `[source, target]` pairs across the whole project. `newly_reachable` and `no_longer_reachable` compare destinations from the root, excluding itself. Losing one of two routes need not lose the destination.
- In `head` or `base`, follow `dependency_parent` from a destination back to the root and reverse the steps for one shortest observed path. From any `referring_maps` entry follow `referencer_next` toward the changed package. Its keys include intermediate assets. Neither tree repeats its starting point through a cycle.
- Check `package_count` and `unresolved` in both snapshots. An exact `/Game/` name without a matching file remains a terminal candidate, not a confirmed missing asset. A partial checkout or case change can alter paths. The example refuses ambiguous package names, read or parse errors and import tables the reader marks incomplete within its default 512 KiB prefix. To allow larger tables in both trees, put `--max-header-bytes 1048576` before the paths (after `--soft` if present). Record the same ceiling for comparisons.

Import names include the serialized Unreal name number. Zero leaves the name unchanged. For example, numbers 1 and 8 on `/Game/Ramp` identify `/Game/Ramp_0` and `/Game/Ramp_7`, even if an unrelated `Ramp.uasset` also exists. The reader withholds the entire import table on a negative number in a consumed name or more than 8 MiB of numbered package text per table (including repeats). This bounds expansion when many rows share one long stem.

For **soft package references only**, put `--soft` immediately after `--` in the command above. `added_soft` and `removed_soft` replace the import pairs. Both searches now follow only the saved soft table, not mixed paths through imports. For example, if a map imports a label and the label gains a soft link, use the label as the forward root: the map is not a soft referencer of the label. A missing or incomplete selected table stops the comparison. See [registry comparison](benchmarking.md#compare-loose-package-imports-with-an-editor-registry) for per-source gaps and limits.

This reads all `.uasset` and `.umap` files under each supplied directory without workspace filters. Use ordinary files and directories without links. Only distinct, non-self `/Game/` pairs from the selected table count. No plugin mounts, redirects, target filtering, registry classification or dynamic loads are resolved. A path suggests where to review, not a hard load, rebuild requirement or reason to skip tests. This is not a `lintpile check` rule.

### Generated manifests in a cycle

Keep imported assembly definitions in discovery even if a generator owns them. For example, generated A references generated B, B references editable C, and C references A. To check C locally without running file rules or fixes on A and B, select C:

```console
lintpile check Assets/Runtime/Editable.asmdef --format json
```

The [three-member regression](../crates/lintpile-cli/tests/regression/staged.rs) counts one scanned file and reports the same cycle as the full check. A remains the primary location because the group is sorted by assembly name. Read **all** related locations: C comes after B. Group membership does not identify the edge to change. If generated output needs correction, change the generator or its inputs.

Also run `lintpile check --staged` for a Git submission. A change to A alone can close the cycle. Staged checks use the index for all three manifests and can report file warnings on A because it is now selected. Do not drop generated changes or filter out findings by primary path alone. A workspace exclusion removes graph evidence, switching off a rule affects editable files too, and a baseline can hide the entire cycle. None of these controls identifies who owns the output.

### Checking a stack of assembly changes

In a disposable Git repository, commit five files from `A.asmdef` through
`E.asmdef`. Give each its own name and an empty list, for example
`{"name":"A","references":[]}`. Use `vcs = "git"` under `[workspace]` and
`fail_on_categories = []` under `[policy]` in `lintpile.toml` as in the
[fixture](https://github.com/guykisel/lintpile/issues/737). Three
branches independently add A → B, B → C and C → A. No pair forms a cycle.
Now add D → E. The final tree is the same whichever edit lands last.

On a clean, trusted Git checkout of the combined changes, replace
`PARENT_SHA` with the commit just before the last edit and `BASE_SHA` with
the verified starting commit before **any** of these edits. Compare:

```sh
lintpile check --since PARENT_SHA --no-cache --require-source --format json
lintpile check --since BASE_SHA --no-cache --require-source --format json
lintpile check --no-cache --require-source --format json
```

| Changes | Last edit only | Since starting base | Full scan |
| --- | --- | --- | --- |
| D → E last | Clean | Cycle A, B, C | Cycle A, B, C |
| C → A last | Cycle A, B, C | Cycle A, B, C | Cycle A, B, C |
| Replace C → A with C → D | Clean | Clean | Clean |
| Keep C → A but drop B → C | Clean | Clean | Clean |

In the [replay](https://github.com/guykisel/lintpile/issues/737#issuecomment-8110844737),
the starting-base check agreed with a fresh serial application of the edits.
Selecting only D correctly omitted an unrelated cycle. This is a property of
the scope, not evidence against D or a guarantee for other checks. Rebuild
the candidate if a predecessor changes. If an expected input is unavailable,
report the gap rather than treating it as a removal. Keep full verification.

## First three checks to build

### 1. Can the intended target stand alone?

Let projects name roots such as ClientShipping, DedicatedServer, Editor, OfflineTutorial and HeadlessTests. Declare forbidden destinations and allowed interfaces per root. Keep direct bans available independently. A UI layer may use a storage interface while the client is still forbidden from including a particular platform SDK anywhere.

For each selected target, follow only applicable edges. Carry the language, module or asset identity, reference kind, source location, target condition and evidence origin across adapters. A compiler include, a build tool, a runtime load and a hard asset reference have different consequences. Private linkage alone does not settle whether code ships. Prefer evaluated build records for arbitrary C# conditions. Never execute an untrusted build script to lint it.

Report one deterministic shortest path per violation. Compare with the base graph to highlight the new edge even when the forbidden endpoint is unchanged. Analyze the whole relevant graph before filtering reports to a change. Test with diamonds, cycles, duplicate names, mutually exclusive platforms, unresolved edges and an unchanged middle node.

**Example** — Linux server reaches GameUI through a shared inventory module. Point to the new UI dependency and suggest moving the presentation mapping into the client. If the server never selects that branch, stay quiet. If the condition is unknown, request target evidence.

Precedents include [Import Linter's indirect independence checks](https://import-linter.readthedocs.io/en/stable/contract_types/independence/), [Unreal module visibility](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-engine-modules) and [Unity assembly settings](https://docs.unity3d.com/6000.0/Documentation/Manual/class-AssemblyDefinitionImporter.html).

### 2. Can a developer run a meaningful test cheaply?

Designate a small subset of modules such as combat maths, inventory pricing or replay simulation. Check for dependencies on rendering, editor services, live accounts, wall clocks, global randomness and real storage. Permit approved adapters for time, randomness and storage. Use symbol resolution before blocking. A method named Now alone is weak evidence. Unity's No Engine References setting is useful evidence for deliberately isolated assemblies.

Make the test promise measurable. Compare expected suites with discovery and execution reports for the same target, revision and configuration. Distinguish a missing report, zero discovered cases, all skipped, failures and a passing suite. A green process exit can coexist with zero executed tests. Run a small offline test target to verify isolation. Keep real engine integration tests in their own lane.

#### Replay a validation step (experiment)

The [offline replay](../experiments/validation_coverage.py) compares a local Git
diff with a saved GitHub Actions jobs inventory. It models a small part of
Lintpile's own CI, not a built-in check or a reason to skip work. For example,
this push changed a PowerShell fixture and Rust code. With the commits locally
available, run from the checkout root in Bash:

```bash
set -o pipefail
head=$(git rev-parse ff23c5f^{commit})
base=$(git rev-parse "$head^")
gh api --paginate --slurp repos/guykisel/lintpile/actions/runs/51856903498/attempts/1/jobs |
  python -B experiments/validation_coverage.py "$base" "$head" 51856903498 1
```

Expect five successful steps: workspace and fixture tests on each of two
platforms, plus release signature verification on Linux only. The accompanying
Markdown edit is outside the policy. A fixture under a pack's `tests/` is data
even when its extension is `.rs`. Renames contribute both old and new paths.

Use a trusted base/head pair and the matching final attempt for this policy.
The jobs response cannot verify the base, the policy revision or individual
test counts. A missing or ambiguous step is unknown. A skipped step in a
successful job is distinct from a failed step or a job stopped by another
failure. Exit 2 means the replay could not use the evidence (including partial
pages or a different attempt); exit 0 means a report was produced, not that
all validation passed. Never treat unmapped paths as covered.

### 3. Can we deliver the product without the development checkout?

Before cooking, compare declared startup maps, localization catalogs, configuration files, native libraries and required chunks with staging rules. Model base install, optional DLC, remote bundles and server targets separately. A required file excluded by an exact rule can fail early. Dynamic paths with incomplete evidence need review.

After staging, compare the same requirements with the actual file inventory for the same build. Flag missing required files, test fixtures accidentally included in release, and an offline startup path that requires optional content. Follow with a clean-machine launch test. File presence cannot establish loadability.

| Engine | First useful evidence | Example |
|---|---|---|
| Unreal | [RuntimeDependencies and staging](https://dev.epicgames.com/documentation/unreal-engine/integrating-third-party-libraries-into-unreal-engine) plus a target receipt | A plugin links locally but its required runtime library has no staged destination |
| Unity | [Addressables Analyze](https://docs.unity3d.com/Packages/com.unity.addressables@1.21/manual/AnalyzeTool.html) and bundle layout | A common texture appears in multiple bundles. Review download cost and independent delivery before deduplicating |
| Godot | [Export filters](https://docs.godotengine.org/en/4.4/tutorials/export/exporting_projects.html) and the package inventory | The boot scene opens a JSON file excluded from the export |

## More checks worth trying

| Goal | Diagnostic and evidence | Guard against noise |
|---|---|---|
| Refactorability | A private implementation type appears in a public API. Show the exposed member and downstream consumers. Compare exported symbols before and after | Use a resolved public API, account for deliberate re-exports |
| Build time | A common public header gains a heavyweight dependency. Show newly affected translation units and historical compile time | Validate estimates against build traces. Reachability alone is insufficient to skip work or predict elapsed time |
| Understandability | A feature bypasses the documented entry point or imports another feature's internals. Show the supported facade | Require explicit ownership and entry points. Allow documented exceptions for tests and generated bindings |
| Maintainability | Two supposedly independent features repeatedly change together. Show changeset counts in both directions and representative changes | Use complete change groups from the VCS provider. Exclude bulk reformatting, generated code and release bumps. Keep advisory |
| Save and network compatibility | A stable field ID changes type or is reused. Compare against every supported released schema and check for a migration fixture | Separate source, wire and persistence policies as illustrated by [Buf's compatibility categories](https://buf.build/docs/breaking-checkers/). Run old saves through actual migrations |
| Content architecture | A menu acquires a hard reference to an entire level. Show the newly reachable assets and bytes from a matching content report | Separate hard and soft references. Avoid summing shared assets twice or claiming exact resident memory |
| Independent packaging | A plugin reads a sibling checkout or a vendored interpreter resolves only from the author's PATH | Build from an extracted archive with only declared inputs. Validate runtime search paths on each target |
| Policy health | A boundary matches no modules, an exemption has expired or a manifest silently stopped parsing | Explain missing platform coverage and partial checkouts before proposing deletion |

## Adoption and verification

Start with one important promise per project. Record existing violations and flag new ones using stable rule, root, target and destination identities. Show changed paths even when the destination was already reachable. Review exceptions with an owner, rationale and expiry. [ArchUnit's freezing rules](https://www.archunit.org/userguide/html/000_Index.html) provide a precedent for incremental adoption.

Run proposed checks against historical failures and clean changes in shadow mode. Record confirmed early catches, false alarms, unknown coverage, analysis time and the time between each potential finding and the actual failing CI step. Count saved worker time only when the failing work could actually have been avoided. Block on explicit, reproducible contract violations. Keep estimates and maintenance signals advisory.

For Lintpile itself, try two canaries. Verify that default rule libraries stay independent of the runner while standalone binaries may depend on it. Then extract a publishable archive into a clean location and verify its embedded rules without the workspace. These exercise both conditional dependency resolution and distribution completeness.
