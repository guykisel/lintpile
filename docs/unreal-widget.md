# Profile default writes on widget Tick

`unreal/widget-tick-default-write` is an opt-in **hint**, not evidence of a slow frame. A Widget Blueprint might set a text block to the same literal directly on Tick. The compiler's tickability checks do not establish how often that setter runs. Use the reported graph and node names to locate it, measure execution in the Blueprint debugger or a trace, and check invalidations in Slate Insights. Verify that the target itself is stable and that another system does not reset it before considering an event-driven update. There is no automatic edit.

## Export from UE 5.9

In an existing scratch directory outside the project create `widgets.json` with the revision and canonical object paths of the widgets to load:

```json
{"revision":"build-42","widgets":["/Game/UI/Menu.Menu"]}
```

Use a disposable trusted checkout with the required feature mounts and Python plugin available. Loading a project can execute project code. Keep the plan and export local: even without literal text, asset identities and references can be sensitive. From the repository root in PowerShell set `$editor`, `$project` and `$scratch` to absolute paths for UnrealEditor-Cmd, the .uproject and the scratch directory. Use a fresh output filename each run.

```powershell
$env:LINTPILE_WIDGET_PLAN = Join-Path $scratch 'widgets.json'
$env:LINTPILE_WIDGET_OUTPUT = Join-Path $scratch 'UI.unreal-widget.json'
$script = (Resolve-Path 'scripts/export_unreal_widget.py').Path
& $editor $project -unattended -nop4 -nullrhi -run=pythonscript -EnablePlugins=PythonScriptPlugin "-script=$script"
if ($LASTEXITCODE -ne 0 -or !(Test-Path $env:LINTPILE_WIDGET_OUTPUT)) { throw 'Export failed' }
Push-Location $scratch
try { lintpile check --vcs none --no-cache --require-source } finally { Pop-Location }
```

The [exporter](../scripts/export_unreal_widget.py) does not edit or save assets. The offline Unreal pack never launches Unreal. Check that the generated file was selected, readable and within the workspace size limit. Split large plans by widget if needed. Other enabled rules can also report on generated JSON.

## What the evidence means

A minimal positive `UI.unreal-widget.json` for testing without an editor:

```json
{
  "version": 1, "engine": "5.9", "revision": "build-42",
  "widgets": ["/Game/UI/Menu.Menu"],
  "graphs": [{
    "path": "/Game/UI/Menu.Menu:EventGraph", "tick": "K2Node_Event_1",
    "then": "K2Node_CallFunction_2",
    "calls": [{"node": "K2Node_CallFunction_2", "reference": "TextBlock.SetText",
               "defaults": ["InText"], "then": null}]
  }]
}
```

Each record starts at an `entry self.Tick` event directly owned by a listed graph. `then` identifies the next ordinary function call along a unique reciprocal `then` to `execute` link verified by native pin identity. A null successor means **no supported continuation**, not necessarily a disconnected node. Branches, macros, parent calls, reroutes, joins and unavailable pins can end the projection. `defaults` names visible, valid, unlinked inputs with nonempty serialized defaults; linked inputs with stored defaults do not qualify. Replace `["InText"]` with `[]` for a quiet control.

Lintpile checks the scope and chain before reporting at most one witness per event. A malformed or inconsistent snapshot produces `unreal/widget-snapshot-invalid`. The exporter is trusted to identify event kinds and pin links; do not use stale exports. Only text writes, size box width/height overrides and scalar material writes with both parameter name and value supplied by defaults qualify. The only other calls the analysis follows are image and border dynamic material getters. It stops at unknown calls, including possible latent boundaries. A clean result is not coverage of dynamic inputs, disabled events, widget visibility, interprocedural behavior or runtime cost.
