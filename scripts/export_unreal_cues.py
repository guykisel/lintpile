"""Capture the UE 5.9 runtime Gameplay Cue set, not the editor preview set."""

import csv
import importlib
import json
import os
import re
import time
from pathlib import Path
from runpy import run_path
from typing import Any, BinaryIO

load = run_path(str(Path(__file__).resolve().with_name("unreal_json.py")))["load"]


def feature_states(lines: list[str]) -> dict[str, str]:
    start = lines.index(",Plugin,State") + 1
    states = {}
    for line in lines[start:]:
        if line == f"Total Game Feature Plugins: {len(states)}":
            return states
        prefix, name, state = next(csv.reader([line], strict=True))
        if prefix or not name or not state or name in states:
            raise ValueError("Ambiguous Game Feature registration")
        states[name] = state
    raise ValueError("Incomplete ListGameFeaturePlugins output")


def scan_roots(lines: list[str], cue_set: str) -> list[str]:
    prefix = "RuntimeGameplayCueObjectLibrary=(Paths=("
    (library,) = [line.strip() for line in lines if line.strip().startswith(prefix)]
    paths, separator, rest = library[len(prefix) :].partition("),")
    if (
        not separator
        or f"CueSet=\"/Script/GameplayAbilities.GameplayCueSet'{cue_set}'\"" not in rest
        or not rest.endswith("bHasBeenInitialized=True)")
    ):
        raise ValueError("Expected the initialized runtime library for this cue set")
    roots = json.loads(f"[{paths}]")
    if not roots or not all(isinstance(root, str) and root.startswith("/") for root in roots):
        raise ValueError("Expected mounted scan roots")
    return sorted(roots)


def routes(lines: list[str], entries: list[tuple[str, str]]) -> dict[str, str | None]:
    result = {}
    for line in lines:
        if not line.startswith("LogAbilitySystem: Warning:") or " -> " not in line:
            continue
        tag, index = line.removeprefix("LogAbilitySystem: Warning:").strip().split(" -> ")
        if tag in result or not tag.startswith("GameplayCue."):
            raise ValueError("Unexpected or duplicate tag in manager output")
        if index == "unmapped":
            result[tag] = None
            continue
        if not index.isdecimal() or int(index) >= len(entries):
            raise ValueError("Missing cue set index")
        parent, path = entries[int(index)]
        if tag != parent and not tag.startswith(parent + "."):
            raise ValueError("Manager tag does not match the indexed provider")
        result[tag] = path
    if not result or any(result.get(tag) != path for tag, path in entries):
        raise ValueError("Incomplete GameplayCue.PrintGameplayCueNotifyMap output")
    return dict(sorted(result.items()))


def capture_lines(stream: BinaryIO) -> list[str]:
    # The log writer may still be draining even with -FORCELOGFLUSH. Bound
    # the wait for a misconfigured log, and decode only complete lines.
    deadline = time.monotonic() + 5
    data = bytearray()
    while time.monotonic() < deadline:
        data.extend(stream.read())
        if b"LogPython: Lintpile cue capture complete" in data:
            block = data.split(b"LogPython: Lintpile cue capture complete", 1)[0]
            return block.decode("utf-8").splitlines()
        time.sleep(0.05)
    raise ValueError("Use the current commandlet log with -FORCELOGFLUSH -NoLogTimes")


def snapshot(ue: Any, plan: dict, log: Path, revision: str) -> dict:
    registry = ue.AssetRegistryHelpers.get_asset_registry()
    registry.search_all_assets(True)
    registry.wait_for_completion()
    cls = ue.load_class(None, "/Script/GameplayAbilities.GameplayCueSet")
    (cue_set,) = [obj for obj in ue.ObjectIterator(cls) if obj.get_name() == "GlobalGameplayCueSet"]
    manager = cue_set.get_outer()
    path = manager.get_path_name()
    if not re.fullmatch(r"/Engine/Transient\.[\w.:]+", path):
        raise ValueError("Expected a transient runtime manager")
    entries = [
        (
            str(row.get_editor_property("GameplayCueTag").get_editor_property("TagName")),
            row.get_editor_property("GameplayCueNotifyObj").export_text(),
        )
        for row in cue_set.get_editor_property("GameplayCueData")
    ]
    world = ue.get_editor_subsystem(ue.UnrealEditorSubsystem).get_editor_world()
    # UE exposes the direct rows, but not the inherited tag map or runtime roots
    # to Python. Read only the synchronous console output for this capture.
    with log.open("rb") as stream:
        stream.seek(0, 2)
        for command in (
            f"obj dump {path}",
            "ListGameFeaturePlugins -CSV",
            "GameplayCue.PrintGameplayCueNotifyMap",
        ):
            ue.SystemLibrary.execute_console_command(world, command)
        ue.log("Lintpile cue capture complete")
        lines = capture_lines(stream)
    return {
        "version": 1,
        "engine": ue.SystemLibrary.get_engine_version(),
        "manager": manager.get_class().get_path_name(),
        "revision": revision,
        "plan": plan,
        "roots": scan_roots(lines, cue_set.get_path_name()),
        "features": feature_states(lines),
        "routes": routes(lines, entries),
    }


def main() -> None:
    plan = load(Path(os.environ["LINTPILE_CUE_PLAN"]))
    dest = Path(os.environ["LINTPILE_CUE_OUTPUT"])
    if not dest.name.endswith(".unreal-cues.json"):
        raise ValueError("Use a new *.unreal-cues.json file")
    result = snapshot(
        importlib.import_module("unreal"),
        plan,
        Path(os.environ["LINTPILE_CUE_LOG"]),
        os.environ["LINTPILE_CUE_REVISION"],
    )
    with dest.open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(result, stream, indent=2, ensure_ascii=False)
        stream.write("\n")


if __name__ == "__main__":
    main()
