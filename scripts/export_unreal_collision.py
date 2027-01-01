"""Capture UE 5.9 editor collision channels and resolved template responses."""

import importlib
import json
import os
import re
import time
from pathlib import Path
from runpy import run_path
from typing import Any, BinaryIO

load = run_path(str(Path(__file__).resolve().with_name("unreal_json.py")))["load"]


def aliases(text: str) -> list[dict]:
    """Only dedicated, unconditional headers; never guess through a preprocessor."""
    rows = []
    in_comment = False
    names = set()
    for number, line in enumerate(text.splitlines(), 1):
        if line.rstrip().endswith("\\"):
            raise ValueError("Continued lines are unsupported")
        if in_comment or line.lstrip().startswith("/*"):
            body = line if in_comment else line.lstrip()[2:]
            _, end, after = body.partition("*/")
            if after.strip():
                raise ValueError("Expected standalone block comment")
            in_comment = not end
            continue
        code = line.partition("//")[0].strip()
        if not code or code == "#pragma once":
            continue
        match = re.fullmatch(r"#\s*define\s+([A-Za-z_]\w*)\s+ECC_(\w+)", code, re.ASCII)
        if not match:
            raise ValueError(f"Expected a dedicated collision alias header at line {number}")
        if match[1] in names:
            raise ValueError("Repeated macro")
        names.add(match[1])
        slot = re.fullmatch(r"GameTraceChannel([1-9]|[1-4][0-9]|50)", match[2])
        if slot:
            rows.append({"name": match[1], "slot": int(slot[1]), "line": number})
    if in_comment:
        raise ValueError("Unterminated comment")
    return rows


def settings(lines: list[str]) -> tuple[dict[int, str], list[dict]]:
    channels: dict[int, str] = {}
    redirects = []
    for raw in lines:
        line = raw.strip()
        if line.startswith("DefaultChannelResponses("):
            row = re.fullmatch(
                r"DefaultChannelResponses\(\d+\)=\(Channel=ECC_GameTraceChannel([1-9]|[1-4][0-9]|50),"
                r'(?:\w+=\w+,)*Name="([^"\\]+)"\)',
                line,
            )
            if not row or int(row[1]) in channels:
                raise ValueError("Ambiguous collision channel dump")
            channels[int(row[1])] = row[2]
        elif line.startswith("CollisionChannelRedirects("):
            redirect = re.fullmatch(
                r'CollisionChannelRedirects\(\d+\)=\(OldName="([^"\\]+)",NewName="([^"\\]+)"\)',
                line,
            )
            if not redirect:
                raise ValueError("Unsupported channel redirect")
            redirects.append({"old": redirect[1], "new": redirect[2]})
    if not channels:
        raise ValueError("No custom collision channels in the editor dump")
    return channels, redirects


def responses(lines: list[str], slot: int, name: str) -> list[dict]:
    prefix = "LogCollisionCommands: "
    rows = [line.removeprefix(prefix) for line in lines if line.startswith(prefix)]
    profiles = []
    for response in ("Block", "Ignore", "Overlap"):
        count = rows.index("-" * 70)
        expected = (
            f"Found {count} profiles with '{response}' response to channel "
            f"'ECC_GameTraceChannel{slot}' ('{name}')"
        )
        if rows[count + 1 : count + 2] != [expected]:
            raise ValueError("Incomplete profile response or channel name disagreement")
        profiles.extend({"name": row, "response": response} for row in rows[:count])
        rows = rows[count + 2 :]
    if rows or not profiles:
        raise ValueError("Unexpected collision profile output")
    return profiles


def capture(ue: Any, stream: BinaryIO, commands: list[str], label: str) -> list[str]:
    stream.seek(0, os.SEEK_END)
    marker = f"Lintpile collision capture {label} complete"
    for command in commands:
        ue.SystemLibrary.execute_console_command(None, command)
    ue.log(marker)
    deadline = time.monotonic() + 8
    data = bytearray()
    while time.monotonic() < deadline:
        data.extend(stream.read())
        end = data.find(f"LogPython: {marker}".encode())
        if end >= 0:
            return data[:end].decode("utf-8").splitlines()
        time.sleep(0.05)
    raise ValueError("Use the current commandlet log with -FORCELOGFLUSH -NoLogTimes")


def snapshot(ue: Any, plan: dict, revision: str, log: Path) -> dict:
    root = Path(ue.Paths.convert_relative_path_to_full(ue.Paths.project_dir())).resolve()
    header = (root / plan["header"]).resolve(strict=True)
    if not header.is_relative_to(root) or header.suffix != ".h":
        raise ValueError("Expected a project header")
    direct = aliases(header.read_text(encoding="utf-8-sig"))
    channels = []
    with log.open("rb") as stream:
        dump = capture(
            ue, stream, ["obj dump /Script/Engine.Default__CollisionProfile"], "settings"
        )
        names, redirects = settings(dump)
        for slot, name in sorted(names.items()):
            commands = [
                f"Collision.ListProfilesWithResponseToChannel {response} ECC_GameTraceChannel{slot}"
                for response in ("Block", "Ignore", "Overlap")
            ]
            rows = capture(ue, stream, commands, str(slot))
            channels.append({"slot": slot, "name": name, "profiles": responses(rows, slot, name)})
    return {
        "version": 1,
        "engine": ue.SystemLibrary.get_engine_version(),
        "revision": revision,
        "platform": ue.GameplayStatics.get_platform_name(),
        "plan": plan,
        "aliases": direct,
        "channels": channels,
        "redirects": redirects,
    }


def main() -> None:
    plan = load(Path(os.environ["LINTPILE_COLLISION_PLAN"]))
    dest = Path(os.environ["LINTPILE_COLLISION_OUTPUT"])
    if not dest.name.endswith(".unreal-collision.json"):
        raise ValueError("Use a new *.unreal-collision.json file")
    result = snapshot(
        importlib.import_module("unreal"),
        plan,
        os.environ["LINTPILE_COLLISION_REVISION"],
        Path(os.environ["LINTPILE_COLLISION_LOG"]),
    )
    with dest.open("x", encoding="utf-8", newline="\n") as stream:
        json.dump(result, stream, indent=2, ensure_ascii=False)
        stream.write("\n")


if __name__ == "__main__":
    main()
