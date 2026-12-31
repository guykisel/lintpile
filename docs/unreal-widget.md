# Profile Blueprint Tick paths

`unreal/widget-tick-default-write` is an opt-in **hint**, not evidence of a slow frame. A Widget Blueprint might set a text block to the same literal directly on Tick. The compiler's tickability checks do not establish how often that setter runs. Use the reported graph and node names to locate it, measure execution in the Blueprint debugger or a trace, and check invalidations in Slate Insights. Verify that the target itself is stable and that another system does not reset it before considering an event-driven update. There is no automatic edit.

`unreal/tick-actor-query` is a separate profiling hint for a direct execution path from Actor or ActorComponent `ReceiveTick` or widget `Tick` to `GameplayStatics.GetAllActorsOfClass`, `GetAllActorsOfClassWithTag`, `GetAllActorsWithTag` or `GetAllActorsWithInterface`. The first two can scale with class population; tag-only and interface searches can scan the world. Check call frequency, valid filters, world population and actual query time in Unreal Insights. Tick can be disabled or throttled. Do not replace searches blindly with a cache that goes stale when actors spawn, unload or change tags.

## Export from UE 5.9

Keep [unreal_json.py](../scripts/unreal_json.py) beside the exporter. Use each JSON field name only once per object in the plan.

In an existing scratch directory outside the project create `widgets.json` with the revision and canonical object paths of the widgets to load:

```json
{"revision":"build-42","widgets":["/Game/UI/Menu.Menu"]}
```

For Actor Blueprints, use a separate plan with `actors` instead of `widgets` and an output name ending in `.unreal-actor.json`. For example:

```json
{"revision":"build-42","actors":["/Game/Actors/Director.Director"]}
```

The exporter checks that the Blueprint's generated class has an Actor default object. Do not mix asset kinds in one plan. Supply Blueprint asset paths, not generated `_C` class paths.

For ActorComponents use `components` and a `.unreal-component.json` output. For example:

```json
{"revision":"build-42","components":["/Game/Components/Sensor.Sensor"]}
```

The exporter checks the generated class default object against `ActorComponent`, not the parent tag or event name. It reads the component's own `PrimaryComponentTick.bStartWithTickEnabled` default. The Actor's tick settings do not determine its components' tick settings. A component that starts disabled gets no query hint, even though it could be enabled later. Starting enabled does not prove registration, activation or actual frequency. Async physics ticks and state-tree evaluators are outside this check.

Use a disposable trusted checkout with the required feature mounts and Python plugin available. Loading a project can execute project code. Keep the plan and export local: even without literal text, asset identities and references can be sensitive. From the repository root in PowerShell set `$editor`, `$project` and `$scratch` to absolute paths for UnrealEditor-Cmd, the .uproject and the scratch directory. Use a fresh output filename each run.

```powershell
$env:LINTPILE_TICK_PLAN = Join-Path $scratch 'widgets.json'
$env:LINTPILE_TICK_OUTPUT = Join-Path $scratch 'UI.unreal-widget.json'
$script = (Resolve-Path 'scripts/export_unreal_widget.py').Path
& $editor $project -unattended -nop4 -nullrhi -run=pythonscript -EnablePlugins=PythonScriptPlugin "-script=$script"
if ($LASTEXITCODE -ne 0 -or !(Test-Path $env:LINTPILE_TICK_OUTPUT)) { throw 'Export failed' }
Push-Location $scratch
try { lintpile check --vcs none --no-cache --require-source } finally { Pop-Location }
```

The existing `LINTPILE_WIDGET_PLAN` and `LINTPILE_WIDGET_OUTPUT` pair still works when `LINTPILE_TICK_PLAN` is unset. The [exporter](../scripts/export_unreal_widget.py) does not edit or save assets. The offline Unreal pack never launches Unreal. Check that the generated file was selected, readable and within the workspace size limit. Split large plans by asset if needed. Other enabled rules can also report on generated JSON.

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

Each record starts at an `entry self.Tick` (widget) or `entry self.ReceiveTick` (Actor or ActorComponent) event directly owned by a listed graph. `then` identifies the next ordinary function call along a unique reciprocal `then` to `execute` link verified by native pin identity. A null successor means **no supported continuation**, not necessarily a disconnected node. Branches, macros, parent calls, reroutes, joins and unavailable pins can end the projection. `defaults` names visible, valid, unlinked inputs with nonempty serialized defaults; linked inputs with stored defaults do not qualify. Replace `["InText"]` with `[]` for a quiet control.

Lintpile checks the scope and chain before reporting at most one witness per event. A malformed or inconsistent widget snapshot produces `unreal/widget-snapshot-invalid`. The exporter is trusted to identify event kinds and pin links; do not use stale exports. The widget default-write rule only considers text writes, size box width/height overrides and scalar material writes with both parameter name and value supplied by defaults. Both rules stop at the first qualifying hint. Only these known setters and image or border dynamic material getters can precede a query. Analysis stops at unknown calls, including possible latent boundaries. A clean result is not coverage of dynamic inputs, disabled events, widget visibility, interprocedural behavior or runtime cost.

To test the actor query check, change `widgets` to `actors` in the snapshot example, use `GameplayStatics.GetAllActorsWithTag` as the call reference, set `defaults` to `["Tag"]`, and name the file `Test.unreal-actor.json`. The query rule checks execution, not the filter value. `self.GetAllActorsWithTag` is not the engine function and stays quiet. A BeginPlay query does not belong in this projection. Invalid Actor snapshots produce `unreal/actor-snapshot-invalid` rather than a profiling hint.

Component snapshots use the same version and graph format, with `components` instead of `actors`. Each component graph record must also have a Boolean `start_with_tick_enabled` alongside `tick`. Omit this field on Actor and widget records. Missing component defaults or mixed asset scopes produce `unreal/component-snapshot-invalid` in a component file, not a performance hint.
