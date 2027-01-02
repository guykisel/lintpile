# Corpus and performance measurements

`mise run corpus` scans Lintpile plus installed Lyra targets. The [manifest](../corpus/manifest.toml) pins ripgrep. Selecting it fetches source into the configured corpus cache. Keep snapshots and traces outside analyzed roots.

For `kind = "git"`, use a dedicated cache and one directory name per target.
The CLI clones missing entries and only updates clean standalone checkouts with
the expected origin. A pinned revision requires a successful fetch. A linked,
incomplete or modified sample (including ignored files) stops the run. Preserve
any local work and choose a fresh cache directory rather than resetting the
sample. Run one writer at a time and use trusted manifests and cache storage.

Give every target in a manifest a unique name. Snapshots and comparisons use names as keys. The runner rejects duplicate names before scanning, even for optional targets or targets outside `--only`. To compare two sets of exclusions on the same project, give each a different name and reuse the path.

## Finding a corpus

Pick a unit of exposure before searching: calls in Tick, assembly edges or package headers of a particular version, not just repositories. Start with the [stack map](tech-stack-coverage.md). Match the evidence to the question:

| Question | Where to look | Reject or supplement when... |
| --- | --- | --- |
| Can it catch a known defect? | Upstream analyzer regression fixtures, issue-linked bug/fix revisions, starter/solution pairs in the [problem corpus](#known-problem-corpus) | An upstream label tests a different contract. Read the example and record an independent expectation |
| Will ordinary use be noisy? | [Source samples](#source-samples), downstream applications and libraries with the relevant API, including a non-engine sibling | All hits come from one copied tutorial, generated file or test suite |
| Does the reader handle the format? | [Versioned game samples](#games-and-content-libraries), conformance suites, exporters and malformed fixtures | A project version substitutes for the asset's actual writer version, or files are LFS pointers |
| Can it prove a cross-file fact? | A complete small project plus a trusted export from the same target and invocation | Missing dependencies, submodules or generated inputs could explain a missing edge |

For a new source, search by API spelling, file path or failure message in upstream tests and fixes. Check a few actual sites before downloading a large tree. Add a contrasting project or version and reserve a separate project or later revision for evaluation before tuning. Avoid forks and near-duplicates across that split.

Review license, access, storage cost and configuration first. Keep sample code inert and private inputs local. For repeat use, record URL, immutable revision, sparse paths, versions, exclusions and expected opportunities. Follow [source pins](../corpus/sources.toml) and [problem expectations](../corpus/problems.toml) for their different roles. Keep one-off exploration out of required suites. Recheck identities before refreshing any pin.

For untrusted public repository discovery, start with the [metadata-only config inventory](config-inventory.md). It does not check out source or load project policy.

## Scan a trusted repository

Only use `scan-repo` when you trust the sample configuration. The command loads project policy even in shadow mode.

From the Lintpile checkout, use Python 3.11+, Git and the configured Rust toolchain. No manifest entry is required. Unset `LINTPILE_CONFIG` before running `scan-repo`. An explicit config can change the workspace root, so the task refuses this override before building or fetching. `LINTPILE_RULE_DIRS` can still add rules without changing the root. Check those directories before comparing findings.

```sh
mise run scan-repo pre-commit/identify
mise run scan-repo https://github.com/pre-commit/identify.git --ref main --format agent
mise run scan-repo asottile/pyupgrade --strict
```

The [utility](../scripts/scan_repo.py) builds the local debug CLI and shallow-fetches remote HEAD on every run. Use `--ref` for a branch, tag or full commit ID available from the remote. The exact commit and checkout path go to stderr, so structured output can be redirected to a file. A failed fetch stops the scan.

Snapshots live under `~/.lintpile-corpus/repos-v1`, separate from pinned samples. Repeated scans of a URL reuse one checkout. Run them sequentially. The utility refuses dirty checkouts, including untracked and ignored files. Git LFS objects and submodules are skipped.

After synchronizing the checkout, Lintpile runs `check --no-cache --no-telemetry` from the sample root. This uses the sample configuration if present but skips the incremental disk cache and configured JSONL writes. It does not sandbox Git or the build. Human output includes timing statistics. By default findings are informational. Use `--strict` to respect the project's normal exit policy, including any configured shadow mode.

## Cargo dependencies and developer tools

From a trusted Lintpile checkout, run `mise run corpus-upstream` for this workspace or pass another project's **lockfile**, not a checkout to execute:

```sh
mise run corpus-upstream --lock ../game/Cargo.lock --depth 2 --limit 64 --seconds 120
```

This separate task builds Lintpile, not the game. For an offline run with an existing trusted scanner, use `python -B scripts/upstream_corpus.py --exe PATH --lock LOCK`. It reads Cargo.lock v3/v4 (up to 4 MiB), treating every source-less package as a root. This inventories resolved edges, including inactive platform, optional and development dependencies; it does not establish what ships. Default depth one scans direct external dependencies. Breadth-first traversal follows only this lock, visits each package index once and records incoming edges within the requested depth. No nested resolution, downloads, target builds, plugins, fixes or change to `lintpile check`.

Only checksum-matching crates.io `.crate` archives in Cargo's standard sparse registry cache are supported. Pass `--cache DIR` for a different trusted archive directory. A lock checksum ties bytes to the supplied lock, not a trusted publisher. To include the **repository** snapshot of ripgrep 16.0.0 from `mise.toml`, separately save [the pinned source archive](https://codeload.github.com/BurntSushi/ripgrep/tar.gz/669cb4c755db20b26c3af3d923c042ae224c7496) and pass `--ripgrep PATH`. The script verifies both pin and archive digest. Recheck both when upgrading or if archive packaging changes. This does not replace the older ripgrep benchmark.

Each target gets an isolated root with only regular `.rs` sources and an empty trusted config. This excludes other languages and project context. The default 64 targets (tool first), 120 seconds, 10,000 archive entries and 256 MiB expanded across all targets bound wide graphs as well as deep ones. Time is checked between operations and enforced on scanner processes, not a hard deadline on filesystem I/O. Per input: 8 MiB compressed, 64 MiB expanded (some parser crates exceed 32 MiB), 8 MiB per source, 16 MiB report read limit. These are local smoke-test budgets; revisit against measured corpus sizes before broadening coverage.

JSON indexes and parents are zero-based positions in the lock's `package` array (`-1` for the tool). Compare `identity` per target on the same lock and pins: it hashes sorted full diagnostic record hashes including duplicates. Use `--reports NEW_DIR` outside the repository to retain private `<index>.json` reports; treat their contents as untrusted. Findings do not fail the task or establish upstream defects. Missing, unsupported, mismatched, failed, partial, empty or budget-limited scans exit nonzero; `omitted` counts unattempted targets within the selected depth. An invalid lock or stale tool pin is an input error, not a clean run.

### Prepare missing public crates (optional)

For your own trusted Cargo workspace, `cargo fetch --locked` may already have populated Cargo's cache. Cargo fetch and vendor need a manifest and can contact other sources. For a **trusted public lockfile only**, run this separate task from Lintpile. Use a dedicated private directory outside both projects, not Cargo's live registry.

```sh
mise run fetch-upstream --lock ../game/Cargo.lock --cache ~/.lintpile-corpus/crates
# Review the indexed packages and replace SHA256 with the preview's lock value.
mise run fetch-upstream --lock ../game/Cargo.lock --cache ~/.lintpile-corpus/crates --download-public SHA256
mise run corpus-upstream --lock ../game/Cargo.lock --cache ~/.lintpile-corpus/crates
```

The preview reads local files only. Confirming the lock authorizes sending missing crates.io names and versions to `static.crates.io` over HTTPS. The digest catches a changed lock; it cannot establish that names are public. Do not confirm a private or unreviewed lock. No alternate hosts, Git dependencies, redirects, credentials, builds or extraction. Scanning never invokes this step.

Match `--depth` and `--limit` to your scan (defaults 1 and 64). Fetch starts at the beginning; increase the limit for a longer prefix. Verified files cost no requests. Default `--max-mib 64` bounds total declared response body bytes; unknown sizes and individual archives over the scanner's 8 MiB cap are refused. `--seconds 120` is checked between operations, not a hard deadline on blocking I/O. Rerun after interruption. Only checksum-matching files are published, using a hard link on a filesystem that supports it. Existing files are never replaced.

JSON uses the same lock indices as the scanner. Exit 1 means incomplete coverage (including `missing` on preview, `unsupported` sources and `omitted` targets). `conflict` means inspect the local entry or use a fresh directory. `checksum` means the response did not match the lock. `failed` includes transfer and filesystem errors. Exit 2 means check the arguments, lock or confirmation.

### Resume a scan or reuse package results

```sh
mise run corpus-upstream --depth 8 --results ~/.lintpile-corpus/summaries > ~/page1.json
# If page1.json has a non-null next, pass that exact string as TOKEN:
mise run corpus-upstream --depth 8 --results ~/.lintpile-corpus/summaries --resume TOKEN > ~/page2.json
```

Each command scans one bounded page and prints only its own rows. Keep the pages outside scanned roots. `start` is the zero-based position in the traversal, not a package ID. For combined coverage concatenate rows in order, dropping a trailing `budget` row only when the next page retries that target. `failed` counts non-budget coverage failures across pages. Incomplete pages exit 1, as does a final page with earlier failures. A null `next` with `budget` means no progress: inspect the target or increase the time allowance and retry that page. The scanner never automatically schedules another run.

Use only your own tokens. They detect accidental changes to the lock, executable, runner policy, depth or tool selection, not malicious edits. A mismatch exits 2. Page size and time can change. A continuation does not recheck earlier inputs; start over to retry missing packages or revalidate the full graph.

`--results` is optional and separate from the archive cache. Use a private trusted local directory, never one supplied by the scanned project. Only complete summaries are saved. Each hit still requires a present archive with the expected checksum; identical packages can be reused across locks. Executable or scanner script changes invalidate reuse. `cache_hits` counts reused rows on this page. Delete the directory to reclaim space. For fresh full reports instead, use `--reports` with a new directory per page.

## Source samples

Use [setup_corpus.py](../scripts/setup_corpus.py) with Python 3.11+ and a recent Git supporting `clone --revision`. The script uses the standard library and installs sparse, revision-pinned checkouts under the user's `.lintpile-corpus` directory. It refuses modified or mismatched existing checkouts. It never builds or runs sample code.

```sh
mise exec -- python -B scripts/setup_corpus.py
mise exec -- python -B scripts/setup_corpus.py --include-lyra
mise run corpus-samples
```

The optional second command requires access to Epic's Unreal Engine repository. It installs two sparse Lyra checkouts with source, descriptors and configuration. Verify the engine version in each checkout's `Engine/Build/Build.version` when updating the pins. For the [full Lyra sample](https://dev.epicgames.com/documentation/unreal-engine/lyra-sample-game-in-unreal-engine), create the matching project through Fab and point `LINTPILE_LYRA_DIR` at its project directory. A skipped target or an empty scan provides no coverage.

| Target | Source selection | Evidence |
| --- | --- | --- |
| unreal-lyra-source | Epic Lyra, UE 5.9 | C++, module graph and INI. Asset Registry comparison requires content and an export. |
| unreal-lyra-ue6 | [Epic Lyra, ue6-main](https://github.com/EpicGames/UnrealEngine/tree/86bc26025a81900c4492223b5ddb0d51cb4a2a79/Samples/Games/Lyra) | 6.0.0 development snapshot, 825 files. Source checks only. No UE6 package coverage. |
| unity-bossroom | [Unity Boss Room](https://github.com/Unity-Technologies/com.unity.multiplayer.samples.coop/tree/1299ba4fc97d83b634e7d32a86c438ba668d7f9c) | 222 files. [Check the 30 local assembly references](#replay-a-unity-assembly-cycle). |
| godot-platformer | [Godot Platformer](https://github.com/godotengine/godot-demo-projects/tree/64e8cd6dd1495acf1dfa1461d632b9b18abeab0e/2d/platformer) | 35 files, including ten script UID sidecars. [Replay a stale button connection](#replay-a-stale-button-connection). |
| python-flask | [Flask tutorial](https://github.com/pallets/flask/tree/main/examples/tutorial) | Python, templates and project files |
| cpp-catch2 | [Catch2](https://github.com/catchorg/Catch2) | C++ outside Unreal, useful for detecting accidental engine rule activation |
| typescript-ky | [Ky](https://github.com/sindresorhus/ky) | TypeScript client source |
| bash-bats | [Bats](https://github.com/bats-core/bats-core) | Bash libraries |
| lua-socket | [LuaSocket](https://github.com/lunarmodules/luasocket) | Lua modules |

The [source manifest](../corpus/sources.toml) records full commit IDs and sparse patterns. Review both when upgrading. Keep licensed files outside this repository and retain only aggregate metrics here.

### Replay a Unity assembly cycle

`mise run corpus-samples` expects complete source coverage and no assembly cycle when `unity-bossroom` is installed. To check which edges the scanner actually saw, copy only the 15 `Assets/**/*.asmdef` files and `ProjectSettings/ProjectVersion.txt` from `~/.lintpile-corpus/source-v1/unity-bossroom` into an empty temporary directory, preserving paths. Add this `lintpile.toml` there to expose each reference as a diagnostic, not as a recommendation to remove it:

```toml
[linters.arch]
enabled = true
check_circular_dependencies = true

[[linters.arch.boundaries]]
from = "*"
forbid = ["*"]
```

Run a trusted `lintpile check --shadow --no-cache --no-telemetry --vcs none --format json` in the copy. For each `arch/forbidden-dependency`, pair `location.path` with each `related[].location.path`. Compare these directed pairs, including multiplicity, with the paths obtained by joining each JSON `references` entry to an assembly `name`. Normalize path separators. Of 82 references, 30 resolve locally and touch all 15 assemblies. The other 52 have no target in this selection. This pin does not test GUID resolution or Unity compilation conditions.

Add `Unity.BossRoom.Audio` to the `references` of `Unity.BossRoom.Utils` and rerun. Expect one `arch/no-circular-dependencies` group containing only those two manifests. Replacing the added name with `Outside.Sample` or restoring the original clears the cycle. Replacing the Utils manifest with just `{` also clears it, but `metrics.source_coverage.partial_inventories` rises from zero to one. That is lost evidence, not a repair.

### Replay a stale button connection

Run the source setup above, then `mise run corpus-samples`. Check that `godot-platformer` ran: like the other source samples it is optional. Setup uses a new `godot-platformer-uids` directory so it leaves the older 25-file checkout alone. Both copies are quiet for `godot/missing-signal-handler`, but only the new one supplies the script identity needed to catch a stale connection.

To reproduce [the positive control](https://github.com/guykisel/lintpile/pull/915), copy `~/.lintpile-corpus/source-v1/godot-platformer-uids/2d/platformer` to a disposable directory. From the copy, run a trusted `lintpile check --shadow --no-cache --no-telemetry --vcs none --format json` after each edit. Inspect the rule and location, not the shadow exit status. No Godot import is needed.

1. In `gui/pause_menu.gd`, rename only the declaration `_on_quit_button_pressed` to `_on_quit_button_pressex`. Expect one missing handler in `gui/pause_menu.tscn` at bytes `[2194, 2217)`. Resume stays quiet.
2. Move `gui/pause_menu.gd.uid` outside the copy. The warning disappears because the script identity is unavailable, **not** because the connection works. A replacement containing `uid://abcdef` also leaves the check quiet.
3. Restore the original sidecar. The same warning must return. Restore the declaration to clear it.

## Editorial and VFX fixtures

```sh
mise exec -- python -B scripts/setup_corpus.py --media-only
mise run corpus-media
```

The [media manifest](../corpus/media.toml) checks file counts and selected generic diagnostics on timeline and scene metadata. See [media pipelines](media-pipelines.md) for the semantic comparison and limits of these sparse fixtures.

## Games and content libraries

```sh
mise exec -- python -B scripts/setup_corpus.py --games-only
mise run corpus-games
```

The [game manifest](../corpus/games.toml) requires all 20 public [pinned selections](../corpus/game-sources.toml). Setup only checks out data. Keep the samples outside Lintpile and consult each project's asset licenses before redistribution. These sparse selections omit dependencies and are intended for static scans only.

### Unreal package versions

If an older asset reports an invalid `CustomVersionCount`, check the signed legacy version just after the magic. Only `-4` omits the UE3 compatibility word. Custom versions use tag/version pairs at `-2`, GUID/version pairs with individual names at `-3` through `-5`, and GUID/version pairs without names from `-6` onward. The [legacy fixtures](../crates/lintpile-unreal/src/uasset/tests/legacy.rs) check the import after these records in both byte orders.

Each UE5 minor below has a matching `.uproject` EngineAssociation and at least one map with the corresponding `++UE5+Release-5.x` branch in its package summary. Check both when refreshing pins. Upgrading a project can leave assets unchanged. For example, the ActionRoguelike material still records UE 4.25.

| Project | UE minor → map object version | Targets |
| --- | --- | --- |
| [TouchEngine](https://github.com/TouchDesigner/TouchEngine-UE-Samples) | 5.0 → 1004, 5.1 → 1008, 5.2 → 1009, 5.4 → 1012, 5.9 → 1018 | `unreal-5-0`, `unreal-5-1`, `unreal-5-2`, `unreal-5-4`, `unreal-5-9` |
| [ActionRoguelike](https://github.com/tomlooman/ActionRoguelike) | 5.3 → 1009, 5.5 → 1013, 5.6 → 1017, 5.8 → 1018 | `unreal-5-3`, `unreal-5-5-roguelike`, `unreal-5-6-roguelike`, `unreal-5-8-roguelike` |
| Bomber | 5.7 → 1018 | `unreal-bomber` |

For one version, run `mise run corpus-games --only unreal-5-9`. The manifest expects zero invalid headers and no editor-import hints by default. The UE 5.2 and Bomber maps import the `ObjectRedirector` class, not an instance of that class. Both should stay quiet.

`unreal/uasset-circular-reference` reports a cycle of observed package header imports, not a proven hard load or cook failure. Each arrow follows an import. When the cycle omits members of the group, a separate sorted list names the whole group. The baseline fingerprint still identifies the full group. For a single project, the CLI maps `Content/X.UMAP` to `/Game/X`. Only the `.umap` or `.uasset` extension ignores case. With `Plugins/Folder/P.uplugin` declaring content, `Plugins/Folder/Content/X.uasset` is `/P/X`. The descriptor filename, not the folder, supplies the conventional mount. Include the descriptor and all cycle partners in the scan.

The check accepts a unique JSON [plugin descriptor](https://dev.epicgames.com/documentation/en-us/unreal-engine/API/Runtime/Projects/FPluginDescriptor) with `FileVersion` 1–3, `CanContainContent: true` and `ExplicitlyLoaded` absent or false by default. For explicitly loaded content, see [editor registrations](#supply-editor-registrations-for-explicit-plugins). Missing descriptors under `Plugins`, unsupported or ambiguous mounts and duplicate package identities leave coverage incomplete. Independent cycles can still report. This models loose files in the selected snapshot, not plugin activation, custom mounts or registry results. The comparison examples below still take a single project `Content` tree.

For a separate check with supplied registry facts, build a [`PackageGraph`](../crates/lintpile-unreal/src/uasset/cycles.rs) for **one** revision, target and view. `EditorHard` includes game and editor-only hard package links. `EditorHardGame` excludes editor-only links. `CookedHard` requires independent evidence from the selected cook. Neither soft nor header edges complete a hard cycle. Pass `Inventory::Partial` when sources, properties or the export are missing. `cycle_through` then retains known paths but returns `Unknown` instead of proving absence. The CLI does not read registry exports.

To review editor-like names in package headers, opt in in `lintpile.toml`:

```toml
[linters.unreal]
report_editor_imports = true
```

`unreal/uasset-editor-only-ref` now emits hints instead of errors. It still requires `check_uasset` (enabled by default). A `[rules]` severity override alone does not enable the check. A name such as `/Script/UnrealEd` can disappear during cooking, and a package under `/Engine/Editor…` can be cookable. Compare [target-specific evidence](unreal-cook-research.md) before changing an asset.

Unreal writes some localization files as UTF-16LE. For `.archive` and `.manifest` files under `Content/Localization`, the file pack accepts a UTF-16LE BOM with decodable JSON and the expected localization root fields. Require one unsigned integer `FormatVersion`, one string `Namespace` and at least one unambiguous array (`Children` or `Subnamespaces`). Repeating one array name does not disqualify the other. This recognizes the format, not the correctness of translations. It does not supply UTF-8 source to other checks. To require UTF-8 or reject BOMs even here, set `"files/utf8-encoding" = "error"` or `"files/no-bom" = "error"` under `[rules]` with the corresponding file checks enabled.

### Supply editor registrations for explicit plugins

An explicitly loaded plugin can contain content without mounting it automatically. For a trusted, stationary checkout, supply the **expected** build and revision independently of the editor export:

```toml
[linters.unreal.package_registrations]
path = "Evidence/packages.json"
engine = "5.9-cl1"
revision = "abc"
```

Wait for editor discovery and the intended Game Features to register. For each registered package in an explicitly loaded plugin, record the selected source file and the exact long package name observed in that session. For example, with `Plugins/Folder/P.uplugin` declaring content and explicit loading:

```json
{
  "version": 1,
  "engine": "5.9-cl1",
  "revision": "abc",
  "bindings": [
    {"path": "Plugins/Folder/Content/X.uasset", "package": "/P/X"},
    {"path": "Plugins/Folder/Content/Y.umap", "package": "/P/Y"}
  ]
}
```

Use workspace-relative paths with forward slashes. Include the JSON file, descriptors and packages in workspace filters. [Scoped package scans](vcs-inputs.md) bring the unchanged export into the graph. Selecting just the export does not trigger a package scan. Export **only** the selected explicit plugin bindings. Each must agree with one conventional descriptor mount and content path. A mismatched pin, duplicate, conflicting or out-of-scope row invalidates the whole export. Missing registrations leave those identities unknown, not absent. `--require-source` can therefore block even when known cycles report. The normal text read limit applies. The pins are compared, not independently authenticated: refresh both inputs after changes. Don't use this for aliases, custom mount paths or evidence of runtime activation.

The snapshot supplies **identities, not edges**. `unreal/uasset-circular-reference` and the Rust [`package_import_graph`](../crates/lintpile-unreal/src/uasset.rs) query use observed header imports. Query `paths_from` or `paths_to` with `&()` and check inventory before inferring absence. The default scan needs no export. The separate `/Game/` comparison below does not use this setting.

### Compare loose package imports with an editor registry

Use the [offline example](../crates/lintpile-unreal/examples/package_registry.rs) for a trusted, stationary project `Content` directory and a separately captured [version 1 JSON export](../crates/lintpile-unreal/examples/registry.json). No Unreal installation is needed to compare them. Supply the engine build and project revision **from the content checkout**, not by copying labels from an unknown export:

```shell
mise exec -- cargo run --locked -p lintpile-unreal --example package_registry -- ../game/Content ../editor.json 5.9 sample
```

The pins must match exactly. They don't authenticate the files. Use the same project, case and `/Game/` mount on both sides. The reader visits ordinary `.uasset` and `.umap` files without workspace filters, refuses links below the root and ambiguous file identities, and defaults to a 512 KiB prefix per file. Use UTF-8 JSON up to 64 MiB. An export never supplies a filesystem path.

For large tables, both `package_registry` and `package_impact` accept `--max-header-bytes N` before the paths, after `--soft` if present. For example, `--soft --max-header-bytes 8388608` allows up to 8 MiB per package. Record the ceiling (1–67,108,864 bytes) with the results. The reader starts with at most 512 KiB and continues on the same stream only through the selected table's declared end if the summary and layout establish a valid range within budget. An unreadable summary, missing names or early EOF can still prevent comparison. Check the gaps again: a budget sufficient for imports may not reach saved soft references.

1. In a trusted editor project, wait for registry discovery to finish. For each source package, query [package dependencies](https://dev.epicgames.com/documentation/en-us/unreal-engine/API/Runtime/AssetRegistry/IAssetRegistry/GetDependencies) with management and searchable names disabled. Exclude self and other mounts. Use exact long package names with letters, digits, `_`, `+` or `-` in each segment. Keep numbered names distinct.
2. Capture `all`, `hard`, `soft`, and each combination of hard or soft with game or editor-only. Explicitly select both sides of an unrestricted dimension. Do not infer missing dimensions from defaults. Use `queries: null` if a query is unavailable; `[]` means a successful empty query. The comparison checks all three unions by target identity. The same target can appear in multiple sets.
3. Inspect `header_gaps` and `registry_gaps` before interpreting `score`. Missing, unsupported, incomplete and invalid headers are not empty tables. Only paired sources contribute. The example prints the gaps and exits unsuccessfully if none pair. Invalid schema, contradictory sets and mismatched pins fail without a score.
4. Record results separately per engine and revision. Precision against the registry is `confirmed / candidates` (undefined at zero); use `confirmed_hard` or `confirmed_soft` for the respective subset. `missed` counts distinct registry pairs absent from the headers. Don't add overlapping classes. `compared` lists exact targets per source, including unconfirmed and missed pairs. These are editor observations, not load or cook guarantees.

To score **saved soft package references instead of imports**, run the same example with `--soft`:

```shell
mise exec -- cargo run --locked -p lintpile-unreal --example package_registry -- --soft ../game/Content ../editor.json 5.9 sample
```

`evidence: soft_package_references` identifies this view. The [reader](../crates/lintpile-unreal/src/uasset/soft.rs) decodes numbered names in `SoftPackageReferences`, not the separate soft object path list. It supports versioned loose headers with UE4 wire versions 514–522 (UE5 field absent or zero), or 520–522 with UE5 1000–1018. Older string tables and unknown layouts are unsupported. A nonempty list requires its names and rows within the prefix. Limits are 100,000 rows and 8 MiB of expanded names including repeats. An observed zero count needs no import rows. Neither table fills gaps in the other.

A saved soft entry can correspond to a hard-only registry pair. Check `confirmed_soft` and `missed_soft` per source for soft coverage; `score.missed` still compares against **all** registry pairs. For combined coverage intersect the two runs' `compared` source keys first, then union exact pairs, never totals. Keep default import checks separate.

The [synthetic control](../crates/lintpile-unreal/src/uasset/tests/registry.rs) pairs `/Game/Ramp_0` and `/Game/Extra` with the sample export. It confirms one of two candidates, both hard and soft, and misses `/Game/Ramp` once. This tests the comparison, not engine accuracy.

For optional [Lyra](https://dev.epicgames.com/documentation/en-us/unreal-engine/lyra-sample-game-in-unreal-engine) validation, obtain matching content and source, verify actual binary packages and record the editor build, content revision and source count. Export the same project mount only. Source-only corpus pins do not supply these assets. Report unavailable evidence or a reduced sample separately; don't extrapolate to plugins or cooked packages.

### Check World dependencies after registry discovery

A completed search can still miss calculated World dependencies. In a [UE 5.9 calibration](https://github.com/guykisel/lintpile/issues/120#issuecomment-8299206090), a targeted rescan added 4,809 soft-game relationships without changing any asset. The query unions were valid before and after. Check stability before treating a missing editor edge as evidence against another reader.

Run the [offline check](../crates/lintpile-unreal/examples/world_calibration.rs) on a [synthetic capture](../crates/lintpile-unreal/examples/world_calibration.json). **Expected failure:** one external actor appears after discovery. The second transition is stable.

```shell
mise exec -- cargo run --locked -p lintpile-unreal --example world_calibration -- crates/lintpile-unreal/examples/world_calibration.json 5.9 sample
```

To collect a real version 1 capture, use a trusted, stationary copy. Pin the editor build, content and mount configuration independently. Select the same registered World packages and target inventory throughout. Keep the original observations, including any targets outside the comparison scope.

1. **Discovery:** finish `search_all_assets(True)` and `wait_for_completion()` in the editor. From registered on-disk assets, record the exact package identities in scope in `on_disk`. Mark selected World sources `world` and target-only packages `other`. Include plugin mounts explicitly. Never infer the class or a relationship from a filename.
2. **Rescan:** call `scan_files_synchronous(files, True)` on the selected map filenames from the trusted checkout, not paths from a report. Wait for completion. **Repeat** the same forced rescan and wait again.
3. At **each** step independently capture the inventory and [seven package queries](#compare-loose-package-imports-with-an-editor-registry) for each selected World. Intersect each set with the on-disk scope, excluding self. Keep hard/soft overlaps. Use `null` for the entire World row if any query is unavailable, not empty lists. Recheck the pins after capture. Supply expected engine and revision as the last two arguments.

The input is one UTF-8 JSON file up to 64 MiB. Mismatched pins, changed inventories, missing World rows and inconsistent unions fail without a report. Otherwise the report retains all three observations. A `changed` or `unavailable` transition gives a nonzero exit. Changed targets are labelled by conventional same-mount external actor or object path, or `other`, not by inferred ownership. Inspect the original sets for direction and properties. Two `stable` transitions show repeatability only, not complete discovery, inclusion in a cook or runtime loading.

### Game and content checks

| Sample | Files | What to check |
| --- | ---: | --- |
| [Unity Open Project 1](https://github.com/UnityTechnologies/open-project-1) | 32 | Unity 2020.3.17f1 inventory scene, prefabs, C# and paired metadata. Three BOM findings. |
| [Godot 3D kinematic character](https://github.com/godotengine/godot-demo-projects/tree/64e8cd6dd1495acf1dfa1461d632b9b18abeab0e/3d/kinematic_character) | 10 | Player and level scenes, materials, GDScript and UID sidecars |
| [GameMaker Breakout starter](https://github.com/Mizzen-Tech/breakout-clone-starter) | 21 | Project, object, room and sprite metadata plus nine GML events. Generic file checks only. |
| [Bomber](https://github.com/JanSeliv/Bomber/tree/0894f21af0767c2de582aba887aebe5f86add9b6) | 266 | UE 5.7, two maps and 35 assets including external actors. Package version 1018 stores a saved hash before the header size. |
| [Building Escape](https://github.com/UnrealCourse/03_BuildingEscape/tree/c346e42ed2ef62cb46d9f6c5dc374ae93c13a50b/BuildingEscape) | 23 | UE 4.18, one map and four assets using the older summary layout. Starter content excluded. |
| [Tiled examples](https://github.com/mapeditor/tiled/tree/16425af0e532cfdc64b067a6e05ffbcbe035cd45/examples) | 122 | Maps, tilesets, image references and XML in five `.tsx` files |
| [Khronos glTF samples](https://github.com/KhronosGroup/glTF-Sample-Assets) | 26 | Box and SimpleSkin cover embedded and external buffers, a binary container and skinning |
| [Khronos generated tests](https://github.com/KhronosGroup/glTF-Asset-Generator/tree/3d99767e9a67fbfe109f0d298c1e8d909bcac9db/Output) | 138 | Negative meshes and positive primitive modes, JSON metadata, PNG images and binary buffers |
| [Defold examples](https://github.com/defold/defold-examples) | 104 | Project metadata, scripts, collections and asset sidecars |
| [libGDX Super Jumper](https://github.com/libgdx/libgdx-demo-superjumper) | 42 | Core Java, extensionless Gradle wrapper, fonts, images and sound files |
| [BYTEPATH](https://github.com/a327ex/BYTEPATH) | 90 | Lua game code with repeated logic and complex functions, excluding libraries and packaged resources |

These baselines check file counts and selected Lintpile rules. They do not validate mesh semantics or measure game correctness. In the generated glTF sample, all 69 final-newline findings were in text files (32 glTF, 36 JSON, one Markdown). None targeted the 32 buffers or 34 PNG images. If counts change, inspect the affected extensions before accepting a new baseline. Treat upstream style differences and intentional repetition as review candidates.

## Unicode and string checks

```sh
mise exec -- python -B scripts/setup_corpus.py --text-only
mise run corpus-text
```

The [text check](../scripts/check_text.py) uses 515 [BLNS](https://github.com/minimaxir/big-list-of-naughty-strings) entries, 766 [Unicode 17 grapheme test sequences](https://www.unicode.org/Public/17.0.0/ucd/auxiliary/GraphemeBreakTest.txt), 43 valid [JSONTestSuite](https://github.com/nst/JSONTestSuite) strings and 27 [toml-test](https://github.com/toml-lang/toml-test) values. Review expected counts in the check when changing pins.

Each value is JSON-quoted on one physical line followed by a single space. The check compares the CLI's trailing-whitespace diagnostics with independently computed byte spans, one-based Unicode scalar columns and exact snippets. It checks that the input stays unchanged for both LF and CRLF. Grapheme segmentation and terminal display width are outside this test's scope.

CI runs eight built-in cases offline on Windows and Linux. After building the debug CLI, reproduce that subset with `mise exec -- python -B scripts/check_text.py --smoke`.

## Known-problem corpus

The [problem manifest](../corpus/problems.toml) keeps deliberate rule violations and negative controls separate from the larger samples. The setup script checks out selected source files at fixed revisions. It never builds the projects.

```sh
mise exec -- python -B scripts/setup_corpus.py --problems-only
mise run corpus-problems
```

A quiet script is not the same as one the scanner could not read. The source-only
[problem targets](../corpus/problems.toml) set `require_source = true` in
`[targets.expect]`. Oversized, binary or invalid UTF-8 inputs at expected
source paths and symlinked required graph inputs then fail the run before it
writes a snapshot, even when another
file supplies the expected finding count. Metadata-only assets do not need text.

Other targets report incomplete coverage without failing by default. Snapshots
record each target's `source_coverage` separately from fix convergence.
`--compare` flags missing historical coverage as unknown and previous gaps
as incomplete. A zero diagnostic delta does not establish that the same inputs
were read or parsed successfully.

The runner checks the file count and selected rule counts per target. Missing inputs, unknown target names, unregistered rules, rules explicitly set to off and mismatched counts fail the run. Edit `expect` only after reviewing the changed findings. Equal counts can still hide location changes. For a single target, run `mise exec -- cargo run --locked -q -p lintpile-cli -- corpus --manifest corpus/problems.toml --only ruff-cases`.

| Source | Files | Observation on the pinned input |
| --- | ---: | --- |
| [Clang-Tidy C++ fixtures](https://github.com/llvm/llvm-project/tree/4587c4f81f6c17fa47e799a011e095488df420dd/clang-tools-extra/test/clang-tidy/checkers) | 2 | 18 empty catches across the empty-catch and catch-by-reference tests. |
| [Exercism C#](https://github.com/exercism/csharp/tree/d7c5ba3c9ab8593cb0392126745d749fc99fa482/exercises/practice) | 18 | Seven NotImplementedException throws in six starters. The tests and example solutions contribute none. |
| [Docker Official Images tests](https://github.com/docker-library/official-images/tree/9f247351003d1e580476c069a8586237c12d5be8/test/tests) | 3 | Four Bash trace commands, including one gated by DEBUG in spiped-basics. The embedded Dockerfile in the WordPress script contributes none. |
| [Express examples](https://github.com/expressjs/express/tree/43fca52d28a422c8be48fd489cbd4f2d6152bab6/examples) | 25 | 32 console.log calls in JavaScript entry points. Logging a listening port is expected in a demo. |
| [Exercism Lua](https://github.com/exercism/lua/tree/ea560cc6453b8db67111a10e3a3b955645dde4f7/exercises/practice/high-scores) | 3 | The high-scores starter has a TODO comment. The starter, tests and solution produce zero placeholder error findings. |
| [Pallene compiler](https://github.com/pallene-lang/pallene/tree/b814ba20021a154be339896c94ade59dfcdcd1e5/src/pallene) | 27 | Two Lua placeholder errors, one in the parser and one in the intermediate representation generator. |
| [Ruff fixtures](https://github.com/astral-sh/ruff/tree/0dfa810e9aad9a465596768b0211c31dd41d3e73/crates/ruff_linter/resources/test/fixtures) | 5 | Two breakpoints, two identity comprehensions and eight empty exception handlers. |
| [Clippy UI cases](https://github.com/rust-lang/rust-clippy/tree/a1af8474b5fde655471f6bdebee735b89720b9d8/tests/ui) | 11 | Seventeen debug macros, three manual membership searches and six tautological assertions. |
| [Bevy #15867](https://github.com/bevyengine/bevy/pull/15867) | 1 + 1 | `bevy-dbg-before` finds one debug macro in `http.rs`; `bevy-dbg-fixed` finds none. The [upstream replay](upstream-replay.md#run-the-source-probes) also checks the file digests and original byte span. |
| [Rustlings](https://github.com/rust-lang/rustlings/tree/e636ebeffee74f77b0bb1d6efa6e3f530447fa51) | 95 + 95 | Five unfinished macros in exercises, zero in the corresponding solutions. |
| [EditorConfig parser cases](https://github.com/editorconfig/editorconfig-core-test/tree/895b3a65d0d823dbd0acf2bc402376381995d1b1/parser) | 12 | One BOM, two missing final newlines and four trailing whitespace findings. |
| [Biome analyzer cases](https://github.com/biomejs/biome/tree/fe187124fb362f8e52a74609199a9f3b736f55ec/crates/biome_js_analyze/tests/specs/suspicious) | 10 | Three JavaScript debugger statements. Two empty catches each in JavaScript and TypeScript. Documented catches stay quiet. |
| [Project Orion](https://github.com/tomlooman/ActionRoguelike/tree/42a9f05f678373fddc86346b1470e3147d14ace9) | 180 | The BOM and three valid redirects originally produced four INI findings. All four cleared while the separate file hygiene findings remained. |

These are observations under Lintpile's repository policy. Upstream fixtures can intentionally violate a rule or use different settings. The counts measure regression coverage, not upstream defect rates or precision. The Orion target includes project metadata, C++ and configuration without game assets. Collect parser failures and memory separately if needed. The snapshots do not report those metrics.

## Reproducible comparison

Build the base and candidate from separate clean source roots with separate Cargo target directories. Copying executables after two successful builds is not enough: [a shared target returned the base executable twice](https://github.com/guykisel/lintpile/issues/550). Keep the toolchain, features and profile fixed. No shared cache cleanup is needed.

Run this PowerShell block once in each checkout, in the same shell. After the first run, set `$base = $cli`. After the second, set `$candidate = $cli`. Omit `.exe` on Unix.

```powershell
$out = Join-Path $PWD "target/compare-$([guid]::NewGuid())"
mise exec -- cargo build --release --locked -p lintpile-cli --target-dir $out
if ($LASTEXITCODE) { throw 'Build failed' }
$cli = Join-Path $out 'release/lintpile.exe'
git rev-parse HEAD
Get-FileHash -LiteralPath $cli | Format-List Path, Hash
```

Record each revision, absolute executable path and SHA-256 alongside its results. When behavior should differ, first run both binaries on a small input that distinguishes them. For [the Unreal Tick fix](https://github.com/guykisel/lintpile/pull/551), use a separate sample with built-in rules and Unreal 5.5. Inside `Tick`, both versions should flag `(void)LoadObject<UObject>(nullptr, path);` but only the base should flag `(void)sizeof(LoadObject<UObject>(nullptr, path));`. Stop if the expected difference is missing. Identical binaries can be valid for documentation-only changes.

Run both from the same trusted directory containing `corpus/manifest.toml`, with the same configuration. Check for local rule overrides that could mask embedded changes. Keep snapshots outside scanned roots. `corpus --snapshot` requires a new filename for each run. It refuses existing files, including hard links, even when no targets run. Use `--compare` to read a previous snapshot and a distinct fresh path to save the new one.

```powershell
$baseline = Join-Path ([IO.Path]::GetTempPath()) "lintpile-$([guid]::NewGuid()).json"
& $base corpus --only ripgrep --snapshot $baseline
if ($LASTEXITCODE) { throw 'Baseline failed' }
& $candidate corpus --only ripgrep --compare $baseline
if ($LASTEXITCODE) { throw 'Comparison failed' }
```

The runner performs a dry-run fix pass. Snapshots include counts by rule and severity, elapsed time and convergence. Comparison prints the total diagnostic delta. Review individual findings separately. A flat total can conceal both additions and removals.

## Evaluate a rule on a corpus

For a clean, standalone pinned Git checkout, use [evaluate-corpus](corpus-evaluation.md) to compare full diagnostic records. Separate [linter code from labeled challenges](linter-corpus.md) and [replay upstream fixes](upstream-replay.md) when validating the labels.

1. Use the matching setup and smoke commands above. For example, `mise run corpus-problems` checks the pinned expectations, not whether every hit is justified. Identify the exact sample root from its manifest.
2. From that same trusted sample root run each separately built binary by absolute path with `check --no-cache --no-telemetry --format agent`. For older binaries without the telemetry switch, confirm the sample has no enabled telemetry sink before omitting it. Save stdout to separate files **outside** the root. Record exit codes, `context`, effective policy, rule origins, binary revisions and sample pin. Ensure both binaries load the intended rules rather than the same overriding directory. Run a [positive control](rule-validation.md) separately under equivalent settings.
3. Check selected inputs, eligible sites per project/version, skipped files, source coverage and parser failures first. Mark missing or incomparable evidence separately. A zero-hit run with no eligible sites is not a clean control.
4. Compare findings as a multiset by sample, rule, relative path and span. Inspect moves, duplicates, severity, messages and edits separately. Review additions **and removals**, then sample unchanged hits and eligible non-hits. See [revision comparison](rule-testing-strategy.md#compare-analyzer-revisions).
5. Label each reviewed site justified, false alarm, missed defect, correct silence or uncertain. Report sample selection and unresolved counts by group. Precision is justified hits divided by classified hits. Recall needs independently known positives, including misses. Do not extrapolate from deliberately selected regressions to ordinary projects.

**Example (illustrative):** two versions each flag ten sites. One real defect disappears and one demo log appears. The count delta is zero, but the change introduced both a miss and a false alarm. Keep both examples as fixtures before revising the matcher.

Report: `pins and scope | eligible / skipped | added / removed / retained | reviewed labels and unknowns | cost | decision and next test`. Keep raw paths and snippets private. Update expected counts only after explaining the changes.

## Time a full scan

```powershell
$trace = Join-Path ([IO.Path]::GetTempPath()) "lintpile-trace-$([guid]::NewGuid()).json"
mise exec -- cargo run --release --locked -p lintpile-cli -- --trace-perf $trace check --no-cache --stats
mise exec -- cargo run --release --locked -p lintpile-cli -- trace-summary $trace --format json
```

Use untraced release builds for timing. Record compiler, revision, corpus hash, OS, processor, worker count, exclusions, file counts and effective configuration. Compare uncached, primed and one-file-change scans separately. Run at least 20 repetitions for a p95 and report median and p95 wall time. Include peak memory and verify the same diagnostic fingerprints for identical inputs.

Linter times sum work across threads and can exceed elapsed time. File timing comes from `check --stats`. The trace summary groups spans by name. Cached scans still read content for hashing. No latency budget has been established.
