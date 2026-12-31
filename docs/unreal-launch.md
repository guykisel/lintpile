# Check the editor launch map and menu IDs

`unreal/launch-reference` warns when the **effective editor GameDefaultMap** does not resolve to a World, or a required menu entry fails a declared primary ID and class contract. It reads only `*.unreal-launch.json`. Ordinary `.ini` or package scans do not establish Asset Manager registration.

Use Unreal's Asset Audit to investigate registration and Data Validation for project validators. This check adds a repeatable comparison against **your declared launch requirements** that can run offline. It does not test packaging, server defaults, URL overrides, runtime feature activation or successful travel. Some games reconstruct the experience ID from just its name; a type mismatch is a contract violation, not proof that the game fails.

## Export from a trusted UE 5.9 editor project

Keep [unreal_json.py](../scripts/unreal_json.py) beside the exporter. Use each JSON field name only once per object in the plan.

Prepare a JSON plan outside the scan directory. This example expects the Windows editor, a native experience base class and menu assets with `MapID` and `ExperienceID` primary ID properties:

```json
{
  "platform": "Windows",
  "revision": "build-42",
  "complete": true,
  "base": "/Script/Game.Mode",
  "experience_type": "Mode",
  "menus": ["/Game/Menu.Menu"]
}
```

Use canonical object paths. Include only entries required together. Set `complete` to true **only** when the editor has the expected configuration, plugins, mounts and primary scans for both types. Omit optional DLC or disabled features; use separate plans for separately mounted modes. If coverage is uncertain, set `complete` to false: snapshot validation still runs, but no launch warnings are emitted. An empty menu list tests only the default map; the exporter still requires a valid base.

Run on a disposable project copy. Unreal's Python bindings can load entire Worlds while resolving soft references; allow time and memory for asset compilation. Use a fresh, private output directory. In PowerShell, set `$editor` to UnrealEditor-Cmd.exe, `$project` to the absolute .uproject path and `$revision` independently from the project build being checked:

```powershell
$env:LINTPILE_LAUNCH_PLAN = (Resolve-Path ./launch-plan.json).Path
$env:LINTPILE_LAUNCH_REVISION = $revision
$env:LINTPILE_LAUNCH_OUTPUT = Join-Path $scratch 'menu.unreal-launch.json'
$script = (Resolve-Path ./scripts/export_unreal_launch.py).Path
& $editor $project -unattended -nop4 -nullrhi -run=pythonscript -EnablePlugins=PythonScriptPlugin "-script=$script"
if ($LASTEXITCODE -ne 0 -or !(Test-Path $env:LINTPILE_LAUNCH_OUTPUT)) { throw 'Export failed' }
Push-Location $scratch
try { lintpile check --vcs none --no-cache --require-source } finally { Pop-Location }
```

The script refuses overwrites. Verify that the export was scanned. Regenerate it for every build: `unreal/launch-snapshot-invalid` rejects platform and revision disagreement with the embedded plan, but cannot detect replay of a whole old file. Do not use a Windows editor snapshot to validate another platform's config overrides.

## Reading the evidence

Version 1 includes `engine`, `platform`, `revision`, `plan`, `default_map`, `menus`, and `maps` / `experiences` (the two Asset Manager ID lists). Each menu carries its `path`, `map` and `experience`. Each lookup records `requested`, `resolved` (object or generated class path, or null), and either `world` or `subclass` from the engine. The default map is a soft path, not a primary ID.

A listed ID may still fail to load. Conversely, a correctly typed ID resolved through a redirect need not appear in the list. A generated `_C` suffix alone does not prove ancestry. For a warning, inspect the full request and resolved path, check the configured type and class, and repeat with the intended mounts before changing an asset. Never substitute a same-named package under a different mount.
