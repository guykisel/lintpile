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

## Producer contract (version 1)

- Freeze `planned` and `allowed` independently before the run. Bind `invocation` to the exact selectors, list format and contents, flags and fallback policy using a stable ID. Obtain `observed` from the actual run. Do not put secrets or raw commands in labels. Use separate budgets for intentionally broad jobs.
- Record an immutable `config` ID for the effective layers, map defaults, platform additions, plugin activation, Asset Manager recursion and fallback settings. Supply all active mount names. Only attest completeness after resolving these inputs and capturing the final selection and its provenance for that same run. Missing config, mounts or truncated telemetry makes the comparison unknown, not clean.
- Supply unique canonical, case-sensitive long package names using the package-list character set. Normalize redirects and aliases upstream. List each effective root once per distinct source, including defaults, callbacks and fallback enumeration when active. Include the layer or rule identity in the source. An observed root request need not survive filtering. Allowed packages need not be mounted on this run.
- Record actual instigator edges, not possible references from headers. Each edge joins selected packages; each selected package must be reachable from a selected root. Keep distinct reasons but coalesce identical events. Use nonempty single-line labels and paths of at most 256 UTF-8 bytes each. An empty completed selection is valid.

`unreal/cook-selection-invalid` rejects incomplete, inconsistent or unsupported evidence before comparing budgets. A package finding shows one deterministic shortest route (last 12 steps for long routes), not all possible explanations. The check cannot certify the exporter, infer shipping eligibility, or predict saves, bytes or time. Exclude editor-only packages from a shipping budget only after resolving the policy for that target.
