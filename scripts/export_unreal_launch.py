"""Export resolved editor launch references from a trusted Unreal project."""

import importlib
import json
import os
from pathlib import Path
from runpy import run_path
from typing import Any

load = run_path(str(Path(__file__).resolve().with_name("unreal_json.py")))["load"]


def world(ue: Any, requested: str, asset: Any) -> dict:
    return {
        "requested": requested,
        "resolved": asset.get_path_name() if asset else None,
        "world": isinstance(asset, ue.World),
    }


def menu(ue: Any, path: str, base: Any) -> dict:
    api = ue.SystemLibrary
    asset = ue.load_asset(path)
    if not asset or asset.get_path_name() != path:
        raise ValueError(f"Expected canonical menu asset: {path}")
    level = asset.get_editor_property("map_id")
    experience = asset.get_editor_property("experience_id")
    cls = api.get_soft_class_reference_from_primary_asset_id(experience)
    return {
        "path": path,
        "map": world(
            ue,
            api.conv_primary_asset_id_to_string(level),
            api.get_soft_object_reference_from_primary_asset_id(level),
        ),
        "experience": {
            "requested": api.conv_primary_asset_id_to_string(experience),
            "resolved": cls.get_path_name() if cls else None,
            "subclass": bool(cls and ue.MathLibrary.class_is_child_of(cls, base)),
        },
    }


def inventory(ue: Any, name: str) -> list[str]:
    api = ue.SystemLibrary
    ids = api.get_primary_asset_id_list(ue.PrimaryAssetType(name=name))
    return sorted(api.conv_primary_asset_id_to_string(item) for item in ids)


def snapshot(ue: Any, plan: dict, revision: str) -> dict:
    registry = ue.AssetRegistryHelpers.get_asset_registry()
    registry.search_all_assets(True)
    registry.wait_for_completion()
    base = ue.load_class(None, plan["base"])
    if not base or base.get_path_name() != plan["base"]:
        raise ValueError("Expected the canonical experience base class")
    settings = ue.GameMapsSettings.get_game_maps_settings()
    default = settings.get_editor_property("game_default_map").export_text()
    return {
        "version": 1,
        "engine": ue.SystemLibrary.get_engine_version(),
        "platform": ue.GameplayStatics.get_platform_name(),
        "revision": revision,
        "plan": plan,
        "default_map": world(ue, default, ue.load_asset(default) if default else None),
        "menus": [menu(ue, path, base) for path in sorted(plan["menus"])],
        "maps": inventory(ue, "Map"),
        "experiences": inventory(ue, plan["experience_type"]),
    }


def main() -> None:
    plan = load(Path(os.environ["LINTPILE_LAUNCH_PLAN"]))
    dest = Path(os.environ["LINTPILE_LAUNCH_OUTPUT"])
    if not dest.name.endswith(".unreal-launch.json"):
        raise ValueError("Use a new *.unreal-launch.json file")
    result = snapshot(
        importlib.import_module("unreal"), plan, os.environ["LINTPILE_LAUNCH_REVISION"]
    )
    with dest.open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(result, stream, indent=2, ensure_ascii=False)
        stream.write("\n")


if __name__ == "__main__":
    main()
