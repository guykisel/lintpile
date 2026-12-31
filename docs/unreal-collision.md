# Check Unreal collision channels against a project contract

A trace compiled with `#define TRACE_USE ECC_GameTraceChannel1` can start hitting the weapon channel after a config change. UE can detect two declarations for the same slot or a profile naming an unknown channel. Swapping two **valid** slots can pass those checks. `unreal/collision-contract` reports the header line, the alias's actual slot and the editor's resolved `CollisionProfile.DefaultChannelResponses` entry for the intended channel. It never renumbers channels.

## Declare intent

Save a plan outside the scan directory. For example, require `TRACE_USE` to mean `Interaction` and the `Pickup` profile to block that channel:

```json
{
  "platform": "Windows",
  "revision": "build-42",
  "complete": true,
  "header": "Source/Arena/Trace.h",
  "contracts": [
    {"alias": "TRACE_USE", "channel": "Interaction",
     "profiles": [{"name": "Pickup", "response": "Block"}]}
  ]
}
```

Use `profiles: []` for a slot check only. Use current profile names and `Block`, `Overlap` or `Ignore`. Inherited responses count. Lintpile does not infer intent from spelling, require an alias for every channel or require explicit profile overrides. Alias names are case sensitive; channel and profile names use ASCII case-insensitive comparison. As in UE 5.9 `UCollisionProfile::ReturnContainerIndexFromChannelName`, an active name wins over a redirect and only one redirect is followed.

Use one dedicated project-relative UTF-8 header per plan. Only unconditional direct `#define` aliases for `ECC_GameTraceChannel1` through `ECC_GameTraceChannel50` are checked. Engine channel aliases are ignored. `#pragma once`, standalone block comments and `//` comments are supported. The adapter rejects conditional directives, includes, continuations and other unsupported code rather than approximating a build. It cannot see later macro changes in other files. Use `complete: true` only when the named header, revision and loaded platform configuration represent the intended build. An editor capture does not prove cooked target behavior.

## Capture with UE 5.9 and check offline

Keep [unreal_json.py](../scripts/unreal_json.py) beside the exporter. Use each JSON field name only once per object in the plan.

Use a trusted disposable project, a new private scratch directory and absolute paths. In PowerShell from the checkout root, set `$editor` to UnrealEditor-Cmd.exe, `$project` to the .uproject, `$scratch` to the directory and `$revision` independently from the build.

```powershell
$env:LINTPILE_COLLISION_PLAN = (Resolve-Path ./collision-plan.json).Path
$env:LINTPILE_COLLISION_REVISION = $revision
$env:LINTPILE_COLLISION_LOG = Join-Path $scratch 'capture.log'
$out = New-Item -ItemType Directory (Join-Path $scratch 'evidence')
$env:LINTPILE_COLLISION_OUTPUT = Join-Path $out.FullName 'arena.unreal-collision.json'
$script = (Resolve-Path ./scripts/export_unreal_collision.py).Path
& $editor $project -unattended -nop4 -nullrhi -run=pythonscript -EnablePlugins=PythonScriptPlugin "-script=$script" "-abslog=$env:LINTPILE_COLLISION_LOG" -NoLogTimes -FORCELOGFLUSH
if ($LASTEXITCODE -ne 0 -or !(Test-Path $env:LINTPILE_COLLISION_OUTPUT)) { throw 'Capture failed' }
Push-Location $out.FullName
try { lintpile check --vcs none --no-cache --require-source } finally { Pop-Location }
```

The exporter reads the loaded `Default__CollisionProfile` via `obj dump` after config layering and array operations. It queries `Collision.ListProfilesWithResponseToChannel` by enum name, checking each group count and channel identity. This depends on UE 5.9 English editor console output. Inspect `Collision.ListChannels` and `Collision.ListProfiles` if the commands or output differ. Do not substitute raw INI rows. The settings location is the effective channel or profile entry, not a guessed source INI line.

Check that the snapshot was scanned. Version 1 stores the plan, engine, revision, platform, aliases with lines, channels with resolved profile responses and channel redirects. `unreal/collision-snapshot-invalid` rejects mismatched revisions or platforms and ambiguous identities. Partial plans, missing aliases, unknown channels and unobserved profiles do not prove a mismatch. A slot disagreement takes precedence over profile checks. Re-export for each build; matching revision labels cannot detect a replayed file. Keep logs, plans and snapshots private. No engine installation is needed to check exported JSON.
