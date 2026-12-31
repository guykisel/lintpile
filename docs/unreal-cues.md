# Check Gameplay Cue discovery for a known mode

`unreal/cue-provider` compares a required notify with the provider selected by the initialized **runtime** Gameplay Cue set. For example, moving a notify from `/Pack/GameplayCues` to `/Pack/Extra` without registering the extra directory can leave an effect working but its cue unmapped. A feature action validator that rejects empty paths need not catch a nonempty typo. A valid folder name, loaded class list or editor preview is not a runtime mapping.

## Declare only required routes

Use a trusted project and a mode whose feature state you can reproduce. Save a plan outside the scan directory:

```json
{
  "mode": "Arena",
  "revision": "build-42",
  "complete": true,
  "required": [
    {"tag": "GameplayCue.Fire.Blue", "notify": "/Pack/Extra/Fire.Fire_C", "feature": "Pack"},
    {"tag": "GameplayCue.Heal", "notify": "/Game/Cues/Heal.Heal_C", "feature": null}
  ]
}
```

Use the engine's spelling of tags and plugin names. Supply the expected generated class path, including the mount. An inherited route to the named provider is a match. Do not list native-only handlers, optional effects or routes for which any provider will do. `feature: null` means the provider is always required. A named feature gates that requirement on `Registered`, `Loaded` or `Active` in this capture. Use this for projects that install cue paths **at registration**. For activation-only policies capture after activation and omit requirements for inactive features. Absent, unregistered and transitional states are not negative evidence.

`mode` labels the capture; the exporter does not switch modes, mount plugins or start gameplay. Set `complete` to false unless all necessary registrations and scans for the mode have settled. No provider warnings are emitted for partial plans or unobserved tags. A quiet report is not a coverage guarantee.

## Capture in UE 5.9, check offline

Keep [unreal_json.py](../scripts/unreal_json.py) beside the exporter. Use each JSON field name only once per object in the plan.

Use a disposable copy. In PowerShell, set `$editor` to UnrealEditor-Cmd.exe, `$project` to the absolute .uproject path, `$revision` independently from the project build, and `$scratch` to a new private directory. Use absolute paths. Keep the log outside the directory being scanned.

```powershell
$env:LINTPILE_CUE_PLAN = (Resolve-Path ./cue-plan.json).Path
$env:LINTPILE_CUE_REVISION = $revision
$env:LINTPILE_CUE_LOG = Join-Path $scratch 'capture.log'
$out = New-Item -ItemType Directory (Join-Path $scratch 'evidence')
$env:LINTPILE_CUE_OUTPUT = Join-Path $out.FullName 'arena.unreal-cues.json'
$script = (Resolve-Path ./scripts/export_unreal_cues.py).Path
& $editor $project -unattended -nop4 -nullrhi -run=pythonscript -EnablePlugins=PythonScriptPlugin "-script=$script" "-abslog=$env:LINTPILE_CUE_LOG" -NoLogTimes -FORCELOGFLUSH
if ($LASTEXITCODE -ne 0 -or !(Test-Path $env:LINTPILE_CUE_OUTPUT)) { throw 'Capture failed' }
Push-Location $out.FullName
try { lintpile check --vcs none --no-cache --require-source } finally { Pop-Location }
```

Check the exit status and that the JSON was selected. Keep the project log and snapshots private. Re-export for each build; matching embedded revisions do not rule out wholesale replay of a stale snapshot.

## What the snapshot proves

The adapter reads `GameplayCueData` on the single `GlobalGameplayCueSet`. It uses the UE 5.9 development console's `obj dump` for the manager's initialized runtime library and expanded roots, `ListGameFeaturePlugins -CSV` for state and `GameplayCue.PrintGameplayCueNotifyMap` for tag-to-index results. The last command prints **warning-level inventory rows**, not defect reports. The adapter joins indices to typed notify paths and checks direct entries and parent relationships. It requires the corresponding UE log format and a project with Game Features. Missing commands, unexpected indices or unsupported library layouts can stop capture; never substitute an empty inventory.

A `*.unreal-cues.json` version 1 snapshot contains `engine`, `revision`, `manager` (class path), `plan`, `roots` (mounted runtime directories), `features` (name to state) and `routes` (observed tag to provider path or explicit null for unmapped). `unreal/cue-snapshot-invalid` rejects mismatched revisions, missing roots and repeated keys in `features` or `routes`. Supply one observation per feature name or cue tag, even when repeated values agree.

For a mismatch, compare the requested path to the captured roots. A plugin-relative `/Extra` might expand to `/Pack/Extra`; do not blindly prepend a plugin name to an already mounted path. Inside a root, check the tag and competing providers. Outside, check registration and rescan timing. A matching route wins regardless of folder. Neither result proves an effect fired, an asset cooked or a player saw the cue.
