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
