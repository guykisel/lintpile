# Check an Unreal CookList preview before package saves

Use this when you have an explicit package and want to know what else **the commandlet listed**. UE 5.9 can print one instigator for each listed package. That is enough to trace unexpected entries, not to rule out a second request for an already listed package. Use the separate [cook selection report](unreal-cook-selection.md) when you have complete effective settings, mounts and root evidence. Neither check predicts saves or elapsed time.

## Capture one run

Only run the editor on a trusted, disposable project copy. Project code can execute, caches can change and existing cook output can be removed. The exporter itself runs offline. This initial profile covers one `-Package` on Windows, not maps, arbitrary extra flags, multi-platform cooks or incremental jobs.

1. Freeze a plan before launch. Put **only** the `planned` and `allowed` objects from the example below in `plan.json`. Use the full reported engine build, immutable checkout/config revision and `ProjectStem:normal:/Mount/Package`. The two allowances are independent upper bounds, not a list of required outputs. For a restricted control use `single` and insert `-CookSinglePackageNoRefs` immediately before `-Package`.
2. **Reserve a fresh sibling directory before every launch.** A loose `-CookList` can overwrite `CookedSettings.txt` in the default sandbox even without saving packages. A subsequent Zen incremental request can then become a full cook. Earlier captures without an isolated `-OutputDir` are no longer accepted. The preview JSON format is unchanged.

On a trusted Windows runner use a private, disposable workspace with an absolute drive path. Use simple directory and project names (letters, digits, `_` or `-`), no spaces, links or junctions. Run `python -I -B scripts/prepare_unreal_cook_preview.py C:\scratch\Probe\Probe.uproject /Game/Arena` (append `--single` for the restricted profile). This **does not launch Unreal**. It creates a new directory beside the project folder, fails on collision and returns JSON with `directory`, `capture` and `argv` including the project path. Stop on any error. Keep the reservation private; never substitute paths, replay arguments or let another writer redirect it. Export checks the recorded spelling, not filesystem history or aliases.

Have your runner record `capture`, then launch the trusted editor executable with that exact argument array once. Capture stdout bytes separately in a fresh `arena.stdout`; do not let a shell translate `/Game` paths or re-encode stdout. The example below shows the arguments **after** the project path, for one illustrative ID:

```text
-run=Cook -TargetPlatform=Windows -SkipZenStore -ForceDisableSaveGlobalShaders -CookShowInstigators -CookList -unattended -nullrhi -nosound -nop4 -NoSplash -NoCrashDialog -NoAnalytics -NoShaderCompile -UTF8Output -stdout -FullStdOutLogOutput -Package=/Game/Arena -OutputDir=C:/scratch/CookPreview-0123456789abcdef0123456789abcdef/[Platform] -LintpileCapture=0123456789abcdef0123456789abcdef -abslog=C:/scratch/CookPreview-0123456789abcdef0123456789abcdef/capture.log
```

3. From the reserved directory take `capture.log` (copied as `arena.log` below). Pass the **actual** process exit code, capture ID and independently observed revision from the build runner. Stop on any failure. Use a fresh included output path and require that Lintpile scanned it with the Unreal pack enabled. The exporter refuses to overwrite an earlier result. Keep raw logs private; the preview omits the command line but can still contain project names and source paths.

```text
python -I -B scripts/export_unreal_cook_preview.py plan.json arena.log arena.stdout run.unreal-cook-preview.json --capture 0123456789abcdef0123456789abcdef --revision r7 --exit-code 0
lintpile check --require-source run.unreal-cook-preview.json
```

## Example exported preview

```json
{
  "version": 1,
  "capture": "0123456789abcdef0123456789abcdef",
  "planned": {"engine":"5.9.0-61469031+++UE5+Release-5.9","revision":"r7","target":"Windows","invocation":"Probe:normal:/Game/Arena"},
  "allowed": {
    "roots": [{"package":"/Game/Arena","source":"CommandLinePackage"}],
    "selected": ["/Game/Arena"]
  },
  "observed": {"engine":"5.9.0-61469031+++UE5+Release-5.9","revision":"r7","target":"Windows","invocation":"Probe:normal:/Game/Arena"},
  "rows": [
    {"package":"/Game/Arena","instigator":"CommandLinePackage"},
    {"package":"/Tools/Grid","instigator":"/Game/Arena -> HardDependency"}
  ]
}
```

Expect one `unreal/cook-selection-expansion` for Grid with the path from Arena. A root allowance uses the exact printed instigator, including any directory, delegate or default-object label. A package parent followed by `HardDependency`, `SoftDependency`, `StartupSoftObjectPath` or `Unsolicited` is a link. A standalone `StartupSoftObjectPath` or `AssetManagerModifyCook` is a root. `Unsolicited` without a listed parent is not a root. Unknown kinds, duplicate packages and ungrounded links invalidate the preview instead of silently dropping rows.

A literal `+` after the first character of a **printed leaf name** is part of that identity. For example, `/Game/Example++ -> Unsolicited` refers to exactly `/Game/Example++`. Use that same spelling in allowances. This does not permit `+` in a mount, directory, `-Package` selector, required package list or full selection report. The single-package command profile must not interpret a package separator as name data.

The exporter requires exit zero, a warning-free summary, framed completion and matching command, build and package-to-instigator mappings in both streams. Timestamps can differ. Both streams share a producer: agreement cannot detect common omissions, forged logs or a misidentified checkout. A clean preview means only that the **printed** rows fit the budget. Do not replace a final cook or release gate with it.
