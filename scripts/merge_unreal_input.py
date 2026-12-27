"""Combine independently planned Enhanced Input v1 exports before linting."""

import argparse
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


def paths(value: object) -> list[str]:
    if not isinstance(value, list) or not all(isinstance(p, str) for p in value):
        raise ValueError("expected an array of context paths")
    return sorted(value)


def contribution(path: Path, engine: str, plan: dict, scope: list[str]) -> list[dict]:
    part = load(path)
    if (
        set(part) != {"version", "engine", "plan", "contexts"}
        or type(part["version"]) is not int
        or part["version"] != 1
        or part["engine"] != engine
    ):
        raise ValueError(f"{path.name}: expected a v1 export from the pinned engine")
    local = part["plan"]
    if (
        not isinstance(local, dict)
        or local.get("complete") is not True
        or paths(local.get("active")) != scope
        or local != {**plan, "active": local["active"]}
    ):
        raise ValueError(f"{path.name}: scope or plan mismatch")
    rows = part["contexts"]
    if not isinstance(rows, list) or not all(isinstance(row, dict) for row in rows):
        raise ValueError(f"{path.name}: expected context records")
    if paths([row.get("path") for row in rows]) != scope:
        raise ValueError(f"{path.name}: context rows do not cover the assigned scope once")
    return rows


def assemble(schedule: dict, parts: list[Path]) -> dict:
    if set(schedule) != {"engine", "plan", "contributors"}:
        raise ValueError("expected engine, plan and contributors")
    plan = schedule["plan"]
    engine = schedule["engine"]
    expected = schedule["contributors"]
    if not isinstance(engine, str) or not engine.strip():
        raise ValueError("expected a pinned engine version")
    if not isinstance(plan, dict) or plan.get("complete") is not True:
        raise ValueError("assembly requires a complete independent plan")
    for field in ("target", "mode", "revision", "device"):
        if not isinstance(plan.get(field), str) or not plan[field].strip():
            raise ValueError(f"expected a pinned {field}")
    if not isinstance(plan.get("required"), list) or not all(
        isinstance(k, str) for k in plan["required"]
    ):
        raise ValueError("expected required action paths")
    if not isinstance(expected, dict) or not expected:
        raise ValueError("declare at least one contributor")
    if len({name.casefold() for name in expected}) != len(expected):
        raise ValueError("ambiguous contributor filenames")
    if sorted(p.name for p in parts) != sorted(expected):
        raise ValueError("supply every planned contributor filename exactly once")

    active = paths(plan.get("active"))
    assigned = sorted(p for scope in expected.values() for p in paths(scope))
    if len(set(active)) != len(active) or assigned != active:
        raise ValueError("assign each active context to exactly one contributor")

    contexts = []
    for path in parts:
        contexts.extend(contribution(path, engine, plan, paths(expected[path.name])))

    # Keep the mapping evidence intact for the stock validator, including empty bindings.
    return {
        "version": 1,
        "engine": engine,
        "plan": plan,
        "contexts": sorted(contexts, key=lambda row: row["path"]),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("schedule", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("parts", type=Path, nargs="+")
    args = parser.parse_args()
    try:
        if not args.output.name.endswith(".unreal-input.json"):
            raise ValueError("use a new *.unreal-input.json output")
        snapshot = assemble(load(args.schedule), args.parts)
        text = json.dumps(snapshot, ensure_ascii=False, allow_nan=False, indent=2) + "\n"
        payload = text.encode("utf-8")
        with args.output.open("xb") as stream:
            stream.write(payload)
    except (ValueError, OSError) as err:
        parser.error(str(err))


if __name__ == "__main__":
    main()
