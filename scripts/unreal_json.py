"""Shared by the editor scripts and isolated (-I) merger via their own file paths."""

import json
from pathlib import Path


def unique_fields(items: list[tuple[str, object]]) -> dict:
    fields = dict(items)
    if len(fields) != len(items):
        raise ValueError("duplicate JSON field")
    return fields


def load(path: Path) -> dict:
    data = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_fields)
    if not isinstance(data, dict):
        raise ValueError(f"{path.name}: expected a JSON object")
    return data
