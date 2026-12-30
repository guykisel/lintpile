"""Run inside Unreal Editor Python, not in the Lintpile process."""

import importlib
import json
import os
from pathlib import Path
from runpy import run_path
from typing import Any

load = run_path(str(Path(__file__).resolve().with_name("unreal_json.py")))["load"]


def classes(mapping: Any, field: str) -> list[str]:
    return [item.get_class().get_path_name() for item in mapping.get_editor_property(field)]


def export_mapping(ue: Any, mapping: Any) -> dict:
    key = mapping.get_editor_property("key")
    action = mapping.get_editor_property("action")
    if not action or not ue.InputLibrary.key_is_valid(key):
        raise ValueError("Missing action or invalid key; run Unreal Data Validation")
    device = "other"
    if ue.InputLibrary.key_is_gamepad_key(key):
        device = "gamepad"
    elif ue.InputLibrary.key_is_keyboard_key(key):
        device = "keyboard"
    return {
        "action": action.get_path_name(),
        "value_type": str(action.get_editor_property("value_type")),
        "key": key.export_text(),
        "device": device,
        "modifiers": classes(mapping, "modifiers"),
        "triggers": classes(mapping, "triggers"),
    }


def snapshot(ue: Any, plan: dict) -> dict:
    for path in plan["required"]:
        action = ue.load_asset(path)
        if not isinstance(action, ue.InputAction) or action.get_path_name() != path:
            raise ValueError(f"Expected canonical InputAction: {path}")
    contexts = []
    for path in sorted(plan["active"]):
        asset = ue.load_asset(path)
        if not isinstance(asset, ue.InputMappingContext) or asset.get_path_name() != path:
            raise ValueError(f"Expected canonical InputMappingContext: {path}")
        defaults = asset.get_editor_property("default_key_mappings")
        rows = [export_mapping(ue, row) for row in defaults.get_editor_property("mappings")]
        contexts.append({"path": path, "mappings": rows})
    return {
        "version": 1,
        "engine": ue.SystemLibrary.get_engine_version(),
        "plan": plan,
        "contexts": contexts,
    }


def main() -> None:
    plan = load(Path(os.environ["LINTPILE_INPUT_PLAN"]))
    dest = Path(os.environ["LINTPILE_INPUT_OUTPUT"])
    if not dest.name.endswith(".unreal-input.json"):
        raise ValueError("Use a new *.unreal-input.json file")
    result = snapshot(importlib.import_module("unreal"), plan)
    data = json.dumps(result, indent=2, ensure_ascii=False) + "\n"
    with dest.open("x", encoding="utf-8", newline="\n") as stream:
        stream.write(data)


if __name__ == "__main__":
    main()
