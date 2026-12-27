"""Replay selected Lintpile CI obligations from saved GitHub Actions attempt jobs."""

import argparse
import json
import os
import re
import subprocess
import sys

TARGETS = ("ubuntu-latest", "windows-latest")
FIXTURES = "Inline rule fixture tests"
WORKSPACE = "Workspace tests"
SIGNATURE = "Test release signature policy with disposable keys"
PACKS = (
    "crates/lintpile-cli/rules/",
    "crates/lintpile-smells/src/patterns/",
    "crates/lintpile-unreal/src/cpp/patterns/",
)


def obligations(paths):
    # Project policy for this experiment, not inferred from the steps that happened to run.
    required = {("ubuntu-latest", SIGNATURE)}
    unmapped = 0
    for path in paths:
        # A .rs fixture is data for test-rules, not necessarily compiled Rust.
        if path.startswith(PACKS) and ("/tests/" in path or path.endswith((".yaml", ".inc"))):
            step = FIXTURES
        elif path.startswith("crates/") and path.endswith(".rs"):
            step = WORKSPACE
        else:
            unmapped += 1
            continue
        required.update((target, step) for target in TARGETS)
    return sorted(required), unmapped


def inventory(pages, head, run, attempt):
    if not isinstance(pages, list) or not pages:
        raise ValueError
    if any(not isinstance(page["jobs"], list) for page in pages):
        raise ValueError
    jobs = [job for page in pages for job in page["jobs"]]
    if not jobs or any(
        type(page["total_count"]) is not int or page["total_count"] != len(jobs) for page in pages
    ):
        raise ValueError
    ids = set()
    for job in jobs:
        if (
            any(type(job[k]) is not int or job[k] <= 0 for k in ("id", "run_id", "run_attempt"))
            or job["workflow_name"] != "CI"
            or job["head_sha"] != head
            or job["run_id"] != run
            or job["run_attempt"] != attempt
            or job["status"] != "completed"
            or job["id"] in ids
        ):
            raise ValueError
        ids.add(job["id"])
    return jobs


def outcome(jobs, target, step):
    matches = [j for j in jobs if j["name"] == f"check-and-test ({target})"]
    if len(matches) != 1 or matches[0]["conclusion"] not in ("success", "failure"):
        return "unknown"
    steps = [s for s in matches[0]["steps"] if s["name"] == step]
    if len(steps) != 1 or steps[0]["status"] != "completed":
        return "unknown"
    result = steps[0]["conclusion"]
    # A previous failing step may have stopped the job before validation.
    if result == "skipped" and matches[0]["conclusion"] == "failure":
        return "unknown"
    return result if result in ("success", "failure", "skipped") else "unknown"


def replay(paths, pages, head, run, attempt):
    required, unmapped = obligations(paths)
    jobs = inventory(pages, head, run, attempt)
    # Never echo paths, job names or step names from the supplied report.
    return {
        "unmapped_paths": unmapped,
        "checks": [
            {"target": target, "step": step, "outcome": outcome(jobs, target, step)}
            for target, step in required
        ],
    }


def unique(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base")
    parser.add_argument("head")
    parser.add_argument("run", type=int)
    parser.add_argument("attempt", type=int)
    args = parser.parse_args()
    if not all(re.fullmatch("[0-9a-f]{40}", oid) for oid in (args.base, args.head)):
        parser.error("expected full Git commit IDs")
    limit = 8 * 1024 * 1024
    data = sys.stdin.buffer.read(limit + 1)
    try:
        if len(data) > limit:
            raise ValueError
        pages = json.loads(data.decode("utf-8"), object_pairs_hook=unique)
        diff = subprocess.check_output(
            [
                "git",
                "--no-replace-objects",
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--name-only",
                "-z",
                args.base + "^{commit}",
                args.head + "^{commit}",
                "--",
            ],
            env={**os.environ, "GIT_NO_LAZY_FETCH": "1"},
            stderr=subprocess.DEVNULL,
            timeout=30,
        )
        paths = diff.decode("utf-8").split("\0")[:-1]
        report = replay(paths, pages, args.head, args.run, args.attempt)
    except (KeyError, TypeError, ValueError, RecursionError, OSError, subprocess.SubprocessError):
        parser.exit(2, "Unknown coverage: invalid, incomplete or mismatched evidence.\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
