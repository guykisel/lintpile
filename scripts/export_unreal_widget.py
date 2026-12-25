"""Export a read-only projection of Actor or Widget Blueprint Tick paths in Unreal Editor."""

import importlib
import json
import os
from pathlib import Path
from typing import Any


def next_call(node: Any) -> Any:
    """Require one reciprocal then -> execute edge inside the listed graph."""
    start = node.find_then_pin()
    if not start.is_valid() or str(start.get_pin_name()) != "then":
        return None
    links = start.list_connected_pins()
    if len(links) != 1 or not links[0].is_valid():
        return None
    end = links[0]
    target = end.get_owning_node()
    if not target or target.get_outer() != node.get_outer():
        return None
    if target.get_class().get_name() != "K2Node_CallFunction":
        return None
    if str(end.get_pin_name()) != "execute" or not end.is_same_native_pin(
        target.find_execute_pin()
    ):
        return None
    back = end.list_connected_pins()
    if len(back) != 1 or not start.is_same_native_pin(back[0]):
        return None
    return target


def default_inputs(node: Any) -> list[str]:
    # Keep pin identities, never the project's literal values. A linked input
    # may retain a serialized default even though it does not use that default.
    defaults = []
    for pin in node.list_input_pins():
        if pin.is_valid() and not pin.list_connected_pins() and pin.get_pin_value():
            defaults.append(str(pin.get_pin_name()))
    return sorted(defaults)


def tick_path(event: Any, library: Any) -> dict:
    current = next_call(event)
    result = {
        "path": event.get_outer().get_path_name(),
        "tick": event.get_name(),
        "then": current.get_name() if current else None,
        "calls": [],
    }
    seen = set()
    while current and current.get_name() not in seen:
        seen.add(current.get_name())
        following = next_call(current)
        result["calls"].append(
            {
                "node": current.get_name(),
                "reference": library.get_node_reference(current),
                "defaults": default_inputs(current),
                "then": following.get_name() if following else None,
            }
        )
        current = following
    return result


def load_blueprint(ue: Any, path: str, actor: bool) -> Any:
    asset = ue.load_asset(path)
    if not asset or asset.get_path_name() != path:
        raise ValueError(f"Expected canonical Blueprint object path: {path}")
    if actor:
        cls = (
            ue.BlueprintEditorLibrary.generated_class(asset)
            if isinstance(asset, ue.Blueprint)
            else None
        )
        if not cls or not isinstance(ue.get_default_object(cls), ue.Actor):
            raise ValueError(f"Expected Actor Blueprint: {path}")
    elif not isinstance(asset, ue.WidgetBlueprint):
        raise ValueError(f"Expected canonical WidgetBlueprint: {path}")
    return asset


def snapshot(ue: Any, plan: dict) -> dict:
    library = ue.BlueprintEditorLibrary
    actor = "actors" in plan
    if actor == ("widgets" in plan):
        raise ValueError("Specify exactly one of actors or widgets")
    kind = "actors" if actor else "widgets"
    tick = "entry self.ReceiveTick" if actor else "entry self.Tick"
    paths = sorted(plan[kind])
    graphs = []
    # Keep strong references until the iterator finishes. Transient compiler
    # copies are not part of the asset's listed graphs.
    owners = {}
    for path in paths:
        asset = load_blueprint(ue, path, actor)
        for graph in library.list_graphs(asset):
            owners[graph.get_path_name()] = asset
    for event in ue.ObjectIterator(ue.K2Node):
        if event.get_class().get_name() != "K2Node_Event":
            continue
        if event.get_outer().get_path_name() not in owners:
            continue
        if library.get_node_reference(event) == tick:
            graphs.append(tick_path(event, library))
    return {
        "version": 1,
        "engine": ue.SystemLibrary.get_engine_version(),
        "revision": plan["revision"],
        kind: paths,
        "graphs": sorted(graphs, key=lambda g: (g["path"], g["tick"])),
    }


def main() -> None:
    prefix = "LINTPILE_TICK" if "LINTPILE_TICK_PLAN" in os.environ else "LINTPILE_WIDGET"
    plan = json.loads(Path(os.environ[f"{prefix}_PLAN"]).read_text(encoding="utf-8"))
    dest = Path(os.environ[f"{prefix}_OUTPUT"])
    suffix = ".unreal-actor.json" if "actors" in plan else ".unreal-widget.json"
    if not dest.name.endswith(suffix):
        raise ValueError(f"Use a new *{suffix} file")
    result = snapshot(importlib.import_module("unreal"), plan)
    data = json.dumps(result, indent=2, ensure_ascii=False) + "\n"
    with dest.open("x", encoding="utf-8", newline="\n") as stream:
        stream.write(data)


if __name__ == "__main__":
    main()
