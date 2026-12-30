# Check Enhanced Input defaults for one mode

An action can be valid and still have no binding on the required device. Unreal's mapping validation checks individual rows. This check compares **required actions** with the **union of active default contexts** you declare. It does not infer feature activation from asset presence. Lintpile reads JSON and never launches the editor.

## Declare the contract

Use a trusted project and a disposable editor checkout. Keep the plan and output private: they contain project paths. Example `plan.json`:

```json
{
  "revision": "build-42",
  "target": "Windows",
  "mode": "Arena",
  "device": "gamepad",
  "complete": true,
  "active": ["/Game/Input/Base.Base"],
  "required": ["/Game/Input/Jump.Jump"]
}
```

Supply canonical object paths, not package names. Choose `gamepad` or `keyboard` (not mouse). Include each active overlay exactly once. Require only actions that must have physical defaults. Exclude intentionally injected, touch-only or rebind-only actions. Set `complete` to `false` when activation, platform redirects or player overrides are unresolved. This validates snapshot shape only, **not** binding coverage. The producer owns the revision, target and completeness assertion. Pin the project, engine and plan together; do not reuse stale output.

## Export and check

Keep [unreal_json.py](../scripts/unreal_json.py) beside the exporter and merger. Use each JSON field name only once per object in the plan.

Run the optional [editor script](../scripts/export_unreal_input.py) with Unreal's Python plugin. From the repository root in PowerShell, set `$editor` and `$project` to the full paths of UnrealEditor-Cmd and a trusted .uproject, and `$scratch` to a fresh directory containing the plan:

```powershell
$env:LINTPILE_INPUT_PLAN = Join-Path $scratch 'plan.json'
$env:LINTPILE_INPUT_OUTPUT = Join-Path $scratch 'Arena.unreal-input.json'
$script = (Resolve-Path 'scripts/export_unreal_input.py').Path
& $editor $project -unattended -nop4 -nullrhi -run=pythonscript -EnablePlugins=PythonScriptPlugin "-script=$script"
if ($LASTEXITCODE -ne 0 -or !(Test-Path $env:LINTPILE_INPUT_OUTPUT)) { throw 'Export failed' }
Push-Location $scratch
try { lintpile check --vcs none --no-cache --require-source } finally { Pop-Location }
```

Use a new output path each time. The script refuses overwrites and reads UE 5.9 `default_key_mappings.mappings`, not deprecated `mappings`. It does not enable game feature plugins or switch target platforms. Run with the intended mounts available. Check the file was selected; generic file and complexity rules can also apply to generated JSON.

A studio exporter can write the same UTF-8 `*.unreal-input.json` version 1 envelope. `plan` is the object above. Add `version: 1`, `engine` (nonempty version string) and `contexts`, an array of objects like this:

```json
{
  "path": "/Game/Input/Base.Base",
  "mappings": [{
    "action": "/Game/Input/Jump.Jump",
    "device": "keyboard",
    "key": "SpaceBar",
    "value_type": "Boolean",
    "modifiers": [],
    "triggers": []
  }]
}
```

The example produces `unreal/input-action-unmapped` because a keyboard binding does not satisfy the gamepad contract. Add an active overlay with a gamepad binding to resolve it. Row devices are `keyboard`, `gamepad` or `other`. Value type, serialized key and mapping-level modifier/trigger class paths are evidence, not a simulation of trigger behavior, priorities or conflicts. `unreal/input-snapshot-invalid` rejects unsupported versions, malformed data and missing or duplicate contexts instead of inferring absent bindings. No runtime playability or cook coverage is claimed.

## When different jobs export the same mode

Checking each file separately can flag an action whose binding is in another
job. Instead, prepare a schedule **before** collecting results. Give each job
the same plan except for `active`, which must contain just its assigned paths.
Use the exact engine version string from your pinned build. For example:

```json
{
  "engine": "5.9",
  "plan": {
    "revision": "build-42",
    "target": "Windows",
    "mode": "Arena",
    "device": "gamepad",
    "complete": true,
    "active": ["/Game/Input/Base.Base", "/Game/DLC/Overlay.Overlay"],
    "required": ["/Game/Input/Jump.Jump", "/Game/Input/Dash.Dash"]
  },
  "contributors": {
    "core.unreal-input.json": ["/Game/Input/Base.Base"],
    "dlc.unreal-input.json": ["/Game/DLC/Overlay.Overlay"],
    "optional.unreal-input.json": []
  }
}
```

Use trusted jobs and unique filenames. Keep the individual v1 exports outside
the scan directory. Even the optional-content job must return a complete
response with `active: []` and `contexts: []` when assigned no paths.
An active context with no bindings instead needs a row with `mappings: []`.

From the checkout root, with a fresh output directory:

```sh
mise exec -- python -I -B scripts/merge_unreal_input.py schedule.json out/Arena.unreal-input.json parts/core.unreal-input.json parts/dlc.unreal-input.json parts/optional.unreal-input.json
```

Only after success, run `lintpile check --vcs none --no-cache --require-source`
in `out`. The [merger](../scripts/merge_unreal_input.py) checks contributor
filenames, declarations and returned paths separately. It rejects partial
responses and mismatched plans, including a different required-action order.
It sorts contexts and never carries old bindings forward. Lintpile still
validates the actual mapping records and evaluates the combined mode.

Filenames identify jobs by convention, not authentication. A reused schedule
and matching old results can still agree. Pin the revision independently and
do not infer the expected contributors or active paths from incoming files.
This procedure needs a known inventory; it cannot prove discovery was complete.
