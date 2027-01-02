"""Compare one trusted World Partition generation log with independent job evidence."""

import argparse
import hashlib
import json
import re
from dataclasses import dataclass
from pathlib import Path
from runpy import run_path

unique_fields = run_path(str(Path(__file__).resolve().with_name("unreal_json.py")))["unique_fields"]
NAME = re.compile(r"[A-Za-z0-9_-]+")
WORLD = re.compile(r"/Game/(?:[A-Za-z0-9_-]+/)*[A-Za-z0-9_-]+")
CELL = re.compile(r"Content of Cell [^\r\n]+ \(([A-Z0-9]{25})\)")
LIMIT = 16 * 1024 * 1024


@dataclass(frozen=True)
class Assignment:
    source: str
    destination: str


@dataclass
class Generation:
    world: str
    maps: set[str]
    actors: dict[str, Assignment]


def external_root(world: str) -> str:
    return "/Game/__ExternalActors__/" + world.removeprefix("/Game/") + "/"


def source_path(world: str, package: str) -> bool:
    # Admit a case-only difference for reporting, never for joining actors.
    prefix = external_root(world)
    return package == world or (
        package[: len(prefix)].lower() == prefix.lower()
        and bool(re.fullmatch(r"[A-Z0-9]/[A-Z0-9]{2}/[A-Z0-9]{22}", package[len(prefix) :]))
    )


def package_record(rows: list[str], i: int, name: str, modern: bool) -> tuple[str, int]:
    key = "Package: " if modern else "Actor Package: "
    if i >= len(rows) or not rows[i].startswith(key):
        raise ValueError(f"{name}: missing source package")
    package = rows[i][len(key) :]
    i += 1
    if modern:
        if i >= len(rows) or rows[i] != "Editor Only: 0":
            raise ValueError(f"{name}: unsupported actor flags or section")
        i += 1
    return package, i


def section(rows: list[str], generation: Generation, destination: str, seen: set[str]) -> None:
    world = generation.world
    label = "Always loaded Actor Count: " if destination == world else "Actor Count: "
    if not rows or not re.fullmatch(label + r"[0-9]{1,7}", rows[0]):
        raise ValueError(f"{destination}: missing actor count")
    expected = int(rows[0][len(label) :])
    root = world + "." + world.rsplit("/", 1)[1] + ":PersistentLevel."
    start = len(generation.actors)
    i = 1
    while i < len(rows):
        row = rows[i]
        i += 1
        modern = row.startswith("[+] /")
        if not modern and not row.startswith("Actor Path: "):
            if any(
                marker in row
                for marker in (
                    ":PersistentLevel.",
                    "Actor Path:",
                    "Package:",
                    "Actor Count:",
                    "Editor Only:",
                )
            ):
                raise ValueError(f"{destination}: unexpected actor field")
            continue
        prefix = ("[+] " if modern else "Actor Path: ") + root
        name = row.removeprefix(prefix)
        if not row.startswith(prefix) or not NAME.fullmatch(name) or name in generation.actors:
            raise ValueError(f"{destination}: invalid or duplicate actor")
        if modern and destination == world:
            raise ValueError("unsupported persistent record")
        package, i = package_record(rows, i, name, modern)
        if not source_path(world, package) or package in seen:
            raise ValueError(f"{name}: invalid or duplicate external package")
        if package != world:
            seen.add(package)
        generation.actors[name] = Assignment(package, destination)
    if len(generation.actors) - start != expected:
        raise ValueError(f"{destination}: actor count mismatch")


def parse(raw: bytes) -> Generation:
    text = raw.decode("utf-8-sig")
    if "\r" in text:
        if not text.count("\n") == text.count("\r") == text.count("\r\n"):
            raise ValueError("mixed or bare carriage returns")
        text = text.replace("\r\n", "\n")
    if text.count("\n") > 500000 or "\0" in text or not text.endswith("\n"):
        raise ValueError("invalid or unterminated log")
    lines = [line.lstrip(" |\t-").rstrip(" \t") for line in text.split("\n")]
    roots = [
        line.removeprefix("[+] Container: ") for line in lines if line.startswith("[+] Container: ")
    ]
    if len(roots) != 1 or len(roots[0]) > 256 or not WORLD.fullmatch(roots[0]):
        raise ValueError("expected one /Game world container")
    world = roots[0]
    result = Generation(world, set(), {})
    seen: set[str] = set()
    headings = [
        i
        for i, line in enumerate(lines)
        if line.startswith("[+] Content of ")
        and not re.fullmatch(r"\[\+\] Content of Grid Level [0-9]+", line)
    ]
    owner = "[+] Content of " + world.rsplit("/", 1)[1] + " Persistent Level"
    if len(headings) < 2 or lines[headings[0]] != owner:
        raise ValueError("expected persistent level followed by cells")
    if lines.index("[+] Container: " + world) >= headings[0]:
        raise ValueError("missing container before persistent level")
    for i, end in zip(headings, [*headings[1:], len(lines)], strict=True):
        destination = world
        if i != headings[0]:
            match = CELL.fullmatch(lines[i].removeprefix("[+] "))
            if not match:
                raise ValueError("unsupported cell heading")
            destination += "/_Generated_/" + match[1]
        if destination in result.maps:
            raise ValueError("duplicate destination")
        result.maps.add(destination)
        section(lines[i + 1 : end], result, destination, seen)
    if not result.actors or len(result.actors) != text.count(":PersistentLevel."):
        raise ValueError("empty or unaccounted actor records")
    return result


def actor_name(value: object) -> str:
    if not isinstance(value, str) or not NAME.fullmatch(value):
        raise ValueError("invalid actor name in evidence")
    return value


def inventories(evidence: dict, world: str) -> tuple[dict[str, str], set[str], dict[str, str]]:
    sources, exports = evidence["sources"], evidence["exports"]
    if not isinstance(sources, dict) or not isinstance(exports, dict):
        raise ValueError("expected source and export inventories")
    for actor, package in sources.items():
        actor_name(actor)
        if not isinstance(package, str) or not source_path(world, package):
            raise ValueError("invalid saved package")
    observed: dict[str, str] = {}
    for destination, names in exports.items():
        if destination != world and not re.fullmatch(
            re.escape(world) + r"/_Generated_/[A-Z0-9]{25}", destination
        ):
            raise ValueError("invalid output map")
        if not isinstance(names, list):
            raise ValueError("expected actor list per map")
        for name in names:
            if actor_name(name) in observed:
                raise ValueError(f"{name}: ambiguous export")
            observed[name] = destination
    return sources, set(exports), observed


def compare(raw: bytes, evidence: dict, invocation: str, target: str) -> list[str]:
    log = parse(raw)
    required = {"invocation", "target", "world", "log_sha256", "sources", "exports"}
    if (
        set(evidence) != required
        or not invocation.strip()
        or not target.strip()
        or evidence["invocation"] != invocation
        or evidence["target"] != target
        or evidence["world"] != log.world
        or evidence["log_sha256"] != hashlib.sha256(raw).hexdigest()
    ):
        raise ValueError(
            "expected matching job, target, world and log digest with sources and exports"
        )
    sources, outputs, observed = inventories(evidence, log.world)
    issues = [f"no output evidence: {d}" for d in sorted(log.maps - outputs)]
    issues.extend(f"unlogged output map: {d}" for d in sorted(outputs - log.maps))
    for name in sorted(sources.keys() | observed.keys() | log.actors.keys()):
        if name not in log.actors:
            issues.append(f"{name}: not in generation log")
            continue
        row = log.actors[name]
        if name not in sources:
            issues.append(f"{name}: no source evidence")
        elif sources[name] != row.source:
            issues.append(f"{name}: saved {sources[name]}, logged {row.source}")
        if row.source != log.world and not row.source.startswith(external_root(log.world)):
            issues.append(f"{name}: external path spelling differs from world")
        actual = observed.get(name)
        if actual is not None:
            if actual != row.destination:
                issues.append(f"{name}: exported in {actual}, logged in {row.destination}")
        elif row.destination in outputs:
            issues.append(f"{name}: not in supplied exports for {row.destination}")
    return issues


def read(path: Path) -> bytes:
    with path.open("rb") as stream:
        raw = stream.read(LIMIT + 1)
    if len(raw) > LIMIT:
        raise ValueError("input exceeds 16 MiB")
    return raw


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("evidence", type=Path)
    parser.add_argument("--invocation", required=True)
    parser.add_argument("--target", required=True)
    args = parser.parse_args()
    try:
        evidence = json.loads(read(args.evidence).decode("utf8"), object_pairs_hook=unique_fields)
        if not isinstance(evidence, dict):
            raise ValueError("expected JSON object")
        issues = compare(read(args.log), evidence, args.invocation, args.target)
    except (OSError, ValueError, RecursionError) as error:
        parser.error(str(error))
    print(json.dumps({"issues": issues}, sort_keys=True))
    return int(bool(issues))


if __name__ == "__main__":
    raise SystemExit(main())
