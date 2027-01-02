# Explain a larger Unreal cook selection

A job can request one map and select thousands of packages. Before changing a directory or dependency, ask two questions: which **root requests** were outside the budget, and which **selected packages** were outside it? A second source can request an already allowed package without changing the package count.

Run `lintpile check --require-source run.unreal-cook-selection.json` on an included report with the Unreal pack enabled. Require the artifact and check that it was scanned. Keep the full report within `workspace.max_text_read_bytes`; do not truncate it to fit. This opt-in format is for a trusted project exporter, not raw editor logs. The [package list check](unreal-cook-research.md#check-a-required-package-list-before-cooking) can run earlier, before selection is known.

```json
{
  "version": 1,
  "planned": {"engine":"5.9.0", "revision":"r7", "target":"Win64-Shipping", "invocation":"arena-list-v1"},
  "allowed": {
    "roots": [{"package":"/Game/Arena", "source":"PackageListFile:arena"}],
    "selected": ["/Game/Arena", "/Game/Sky"]
  },
  "observed": {"engine":"5.9.0", "revision":"r7", "target":"Win64-Shipping", "invocation":"arena-list-v1"},
  "config": "shipping-layer-set-4",
  "mounts": ["/Game", "/Tools"],
  "config_complete": true, "mounts_complete": true, "selection_complete": true,
  "actual": {
    "roots": [
      {"package":"/Game/Arena", "source":"PackageListFile:arena"},
      {"package":"/Game/Arena", "source":"DirectoriesToAlwaysCook:Tools/Maps"}
    ],
    "selected": ["/Game/Arena", "/Tools/Grid"]
  },
  "instigators": [{"from":"/Game/Arena", "to":"/Tools/Grid", "reason":"SoftDependency"}]
}
```

`unreal/cook-selection-expansion` reports the second request for Arena and the path to Grid. The totals match, but Grid is not Sky. These are upper bounds: an unused allowance is not an omission. Review the specific source or dependency before approving a wider budget. A runtime string load might justify it.

For an earlier check using only native `-CookList` output, use the [CookList preview](unreal-cook-preview.md). Do not treat its single printed instigator as a complete root inventory.

## Trace a literal through editor dependencies

The [loader selection query](../crates/lintpile-unreal/src/cpp/loader_selection.rs) answers a narrower question than “will this load succeed?” It joins a C++ occurrence to the editor registry's **hard game** dependencies and looks up each exact package in one job's actual selection. It does not change the hardcoded path warning.

Try the [offline example](../crates/lintpile-unreal/examples/loader_selection.rs). Save the first report above as `run.unreal-cook-selection.json`, this source as `Arena.cpp` and the following [registry export](../crates/lintpile-unreal/examples/registry.json) variant as `editor.json` in a temporary directory next to the checkout named `sample`:

```cpp
void Enter() { LoadObject<UWorld>(nullptr, TEXT("/Game/Arena.Arena")); }
```

```json
{
  "version": 1, "engine": "5.9.0", "revision": "r7",
  "sources": [
    {"package": "/Game/Arena", "queries": {
      "all": ["/Game/Map"], "hard": ["/Game/Map"], "soft": [],
      "hard_game": ["/Game/Map"], "hard_editor": [], "soft_game": [], "soft_editor": []
    }},
    {"package": "/Game/Map", "queries": {
      "all": ["/Game/Sky"], "hard": ["/Game/Sky"], "soft": [],
      "hard_game": ["/Game/Sky"], "hard_editor": [], "soft_game": [], "soft_editor": []
    }}
  ]
}
```

From the checkout root (in Git Bash use `MSYS2_ARG_CONV_EXCL=/Game/` before the command):

```sh
mise exec -- cargo run --locked -p lintpile-unreal --example loader_selection -- ../sample/Arena.cpp /Game/Arena ../sample/editor.json ../sample/run.unreal-cook-selection.json 5.9.0 r7 Win64-Shipping arena-list-v1
```

Expect one source site. Arena is `listed`. Follow Sky's `parent` back through Map to Arena: both Sky and Map are `not_listed`, even though Sky was allowed. Sky has `outgoing_known: false` because the export has no query result for it. A successful query means evidence was joined, not that the selection is sufficient.

- Use trusted, stationary inputs. Supply the engine, source revision, target and invocation independently of the reports. The caller must bind the C++ file to that revision. The example accepts up to 8 MiB of UTF-8 source and 64 MiB per JSON file. No editor install is needed.
- Supply a canonical ASCII `/Game/` package. Only single ordinary literals, optionally wrapped in `TEXT`, match; a simple object suffix is stripped. No macro evaluation, concatenation, decoding, redirect resolution, overload binding or proof of execution. A missing exact site, syntax error, ambiguous spelling, incompatible scope or invalid selection returns an error, not an empty success.
- Membership compares exact strings, not package availability. An editor dependency outside the selection vocabulary (such as a name with `+`) is `unrepresentable`. The query rejects non-ASCII identities in the compared sets. A missing or null registry row stops that branch. Even known rows describe only the exported project edges, not external mounts. One shortest known path is retained per package; these are not instigator paths. Soft edges, editor-only edges and serialized imports cannot fill gaps.

### Discover roots instead of naming one

Replace `CPP PACKAGE` with `--all CPP...` to query every distinct exact root. For example, save `void Start() { LoadObject<T>(nullptr, path); FindObject<T>(nullptr, "/Game/Map"); }` as `Other.cpp` in the same sample directory:

```sh
mise exec -- cargo run --locked -p lintpile-unreal --example loader_selection -- --all ../sample/Arena.cpp ../sample/Other.cpp ../sample/editor.json ../sample/run.unreal-cook-selection.json 5.9.0 r7 Win64-Shipping arena-list-v1
```

Read JSON Lines: the first record identifies the scope, supplied sources, unresolved sites and root count (two here). Then expect one review per root in package order. Map occurs in both reviews, but only one site names it directly. Adding another Arena call adds a site, not another traversal. Check the exit status before using output.

Native callers can use `loader_selection::occurrences` without either report. It parses each source once and groups exact sites by package. `unresolved()` includes recognized loader arguments such as `path` or nonportable literals, not every possible load. Zero roots does not prove the project has no loads. Pass the reports to `reviews` to validate all spellings and build one graph. Iterating runs a search per root, so output can grow as roots times packages.

Use distinct canonical path labels for files from the pinned checkout. Repeated labels, syntax errors and incompatible snapshots fail the batch. The example does not resolve filesystem aliases or discover files; it limits source input to 8 MiB per file and 64 MiB total.

## Producer contract (version 1)

- Freeze `planned` and `allowed` independently before the run. Bind `invocation` to the exact selectors, list format and contents, flags and fallback policy using a stable ID. Obtain `observed` from the actual run. Do not put secrets or raw commands in labels. Use separate budgets for intentionally broad jobs.
- Record an immutable `config` ID for the effective layers, map defaults, platform additions, plugin activation, Asset Manager recursion and fallback settings. Supply all active mount names. Only attest completeness after resolving these inputs and capturing the final selection and its provenance for that same run. Missing config, mounts or truncated telemetry makes the comparison unknown, not clean.
- Supply unique canonical, case-sensitive long package names using the package-list character set. Normalize redirects and aliases upstream. List each effective root once per distinct source, including defaults, callbacks and fallback enumeration when active. Include the layer or rule identity in the source. An observed root request need not survive filtering. Allowed packages need not be mounted on this run.
- Record actual instigator edges, not possible references from headers. Each edge joins selected packages; each selected package must be reachable from a selected root. Keep distinct reasons but coalesce identical events. Use nonempty single-line labels and paths of at most 256 UTF-8 bytes each. An empty completed selection is valid.

`unreal/cook-selection-invalid` rejects incomplete, inconsistent or unsupported evidence before comparing budgets. A package finding shows one deterministic shortest route (last 12 steps for long routes), not all possible explanations. The check cannot certify the exporter, infer shipping eligibility, or predict saves, bytes or time. Exclude editor-only packages from a shipping budget only after resolving the policy for that target.

## Check World Partition assignments after cooking

A generated map can contain an actor without the actor's external package appearing as a standalone cooked file. To check one world, compare its `StreamingGeneration-Cook` log against **independent** actor inventories from the same job. Run the [offline checker](../scripts/check_unreal_cells.py) from the checkout, not through `lintpile check`:

```sh
python -I scripts/check_unreal_cells.py generation.log evidence.json --invocation cook-42 --target Windows
```

For example, save this synthetic `generation.log` as UTF-8 with LF including the final newline:

```text
[+] Containers:
 |- [+] Container: /Game/Lake
[+] Content of Lake Persistent Level
 |- Always loaded Actor Count: 1
 |- Actor Path: /Game/Lake.Lake:PersistentLevel.Sun
 |- Actor Package: /Game/Lake
[+] Content of Cell Lake_MainGrid_L0_X0_Y0 (0000000000000000000000001)
 |- Actor Count: 1
 |- [+] /Game/Lake.Lake:PersistentLevel.Pier_2
 |   |- Package: /Game/__ExternalActors__/Lake/A/BC/DEFGHIJKLMNOPQRSTUVWXY
 |   |- Editor Only: 0
```

Supply `evidence.json` from trusted project tooling (no engine exporter included):

```json
{
  "invocation": "cook-42",
  "target": "Windows",
  "world": "/Game/Lake",
  "log_sha256": "4eeccc80c9158b8da7d5252b4227545821eb0c4e1104ee669d28f0a594618fff",
  "sources": {
    "Sun": "/Game/Lake",
    "Pier_2": "/Game/__ExternalActors__/Lake/A/BC/DEFGHIJKLMNOPQRSTUVWXY"
  },
  "exports": {
    "/Game/Lake": ["Sun"],
    "/Game/Lake/_Generated_/0000000000000000000000001": ["Pier_2"]
  }
}
```

- Archive the exact log bytes with their lowercase SHA-256 and a unique job ID bound to the build, revision and settings. Take the expected invocation and target from the job, not the report. Labels and digest catch accidental mixing, not false attestations.
- For the intended actor population, key `sources` by exact actor object name with number, after verifying the owning world and `PersistentLevel` in the saved objects. Use the saved package spelling. Inline actors may share the world. Don't infer actors from registry names or file paths alone.
- Supply the owning map and **every** generated sibling, each with its direct `PersistentLevel` actor export names in scope. Don't copy assignments from the log. Use `[]` only for a checked empty population. Omit unavailable maps or sources to expose gaps, including pointers without payloads. A missing record in all inputs is undetectable.
- Exit 0 means the supplied inventories agree. Exchange Sun and Pier_2 in `exports`: the JSON `issues` list reports both wrong destinations even though counts agree. Exit 1 covers disagreements and missing evidence, not necessarily a cook defect. Exit 2 means invalid or unsupported input, including ambiguous exports.

This narrow reader accepts a single `/Game` world (up to 256 ASCII characters), an always-loaded section and explicit 25-character uppercase alphanumeric cell IDs. It pairs `Actor Path:` with `Actor Package:` or a cell object heading with `Package:` and `Editor Only: 0`. Use ASCII letters, digits, `_` and `-` in world segments and actor names; external actor paths must use the world's directory and 1/2/22 uppercase alphanumeric components. Case differences in that directory are reported, not resolved. Use UTF-8, consistent LF or CRLF, at most 500,000 log lines and 16 MiB per input. Other metadata is not validated. No support for nested containers, remapped identities or implicit cell IDs. Agreement cannot establish shipping eligibility, runtime reachability or which packages need recooking.
