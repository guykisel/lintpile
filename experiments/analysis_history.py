"""Replay static analysis probes from the repository root with full Git history."""

import ast
import hashlib
import statistics
import subprocess
import time
import tomllib
import tracemalloc
from collections import Counter

BASE = "8145491658f5fba718677e47b62c1131f0834410"
TARGET = "94d7af4bfec64c57c48c96759d7bc063cc3ed137"


def git(*args):
    return subprocess.check_output(["git", *args])


def files(rev, *roots):
    return git("ls-tree", "-r", "--name-only", rev, *roots).decode().splitlines()


def graph(inputs, cache=None):
    edges = set()
    for path, raw in inputs.items():
        key = (path, hashlib.sha256(raw).digest()) if cache is not None else None
        if cache is not None and key in cache:
            name, deps = cache[key]
        else:
            obj = tomllib.loads(raw.decode())
            name = obj["package"]["name"]
            deps = [d for d in obj.get("dependencies", {}) if d.startswith("vetkit-")]
            if cache is not None:
                cache[key] = name, deps
        edges.update((name, dep) for dep in deps)
    return edges


def compare(inputs, primed):
    expected = graph(inputs)
    for label, seed in [("full", None), ("cold", {}), ("primed", primed)]:
        samples = []
        for _ in range(101):
            start = time.perf_counter_ns()
            actual = graph(inputs, None if seed is None else seed.copy())
            samples.append((time.perf_counter_ns() - start) / 1000)
            if actual != expected:
                raise ValueError(f"{label} changed dependency edges")
        tracemalloc.start()
        graph(inputs, None if seed is None else seed.copy())
        peak = tracemalloc.get_traced_memory()[1]
        tracemalloc.stop()
        times = sorted(samples[1:])
        print(
            label,
            "median and p95 us",
            round(statistics.median(times)),
            round(times[94]),
            "peak extra traced bytes",
            peak,
        )


def manifests():
    inputs = {
        f: git("show", f"{TARGET}:{f}")
        for f in files(TARGET, "crates")
        if f.endswith("/Cargo.toml") and f.count("/") == 2
    }
    cache = {}
    edges = graph(inputs, cache)
    print("manifests", len(inputs), "edges", len(edges))
    for start in ("vetkit-core", "vetkit-unreal", "vetkit-arch"):
        reached = {start}
        while True:
            new = {src for src, dst in edges if dst in reached} - reached
            if not new:
                break
            reached.update(new)
        print(start, "reverse dependencies", sorted(reached - {start}))
    print("unchanged")
    compare(inputs, cache)
    path = "crates/vetkit-arch/Cargo.toml"
    inputs[path] = inputs[path].replace(b"vetkit-core", b"vetkit-smells")
    edited = graph(inputs)
    if edges - edited != {("vetkit-arch", "vetkit-core")} or edited - edges != {
        ("vetkit-arch", "vetkit-smells")
    }:
        raise ValueError("expected exactly one replaced edge")
    print("one edit")
    compare(inputs, cache)


def functions(rev):
    result = {}
    for path in files(rev, "scripts", "experiments"):
        if path.endswith(".py"):
            tree = ast.parse(git("show", f"{rev}:{path}"))
            for fn in ast.walk(tree):
                if isinstance(fn, ast.FunctionDef):
                    calls = {
                        ast.unparse(c.func).split(".")[-1]
                        for c in ast.walk(fn)
                        if isinstance(c, ast.Call)
                    }
                    result[ast.dump(fn)] = path, fn.name, calls
    return result


def history():
    if git("rev-parse", "--is-shallow-repository").strip() == b"true":
        raise ValueError("use full history to measure co-changes")
    changes = (
        git("log", "--first-parent", "--format=@@%h", "--name-only", TARGET)
        .decode()
        .split("@@")[1:]
    )
    groups = [s.splitlines()[2:] for s in changes]
    small = [g for g in groups if 0 < len(g) <= 20]
    print("first-parent commits", len(groups), "small", len(small))
    for path in ("crates/vetkit-arch/src/lib.rs", "crates/vetkit-core/src/config.rs", "Cargo.toml"):
        hits = [g for g in small if path in g]
        print(path, len(hits), Counter(f for g in hits for f in g if f != path).most_common(3))
    before, after = functions(BASE), functions(TARGET)
    held = [after[k] for k in after if k not in before]
    readers = [c for _, _, c in before.values() if "read_text" in c]
    support = Counter(y for calls in readers for y in sorted(calls) if y != "read_text")
    partner, count = support.most_common(1)[0]
    print(
        "training",
        len(before),
        "held out",
        len(held),
        "read_text with",
        partner,
        count,
        "of",
        len(readers),
    )
    for path, name, calls in held:
        if "read_text" in calls:
            print(path, name, "paired" if partner in calls else "review")


if __name__ == "__main__":
    manifests()
    history()
