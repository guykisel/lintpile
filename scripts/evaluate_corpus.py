"""Evaluate trusted release binaries on one clean, pinned Git sample. No downloads."""

import argparse
import hashlib
import json
import os
import subprocess
import time
from collections import Counter, defaultdict
from pathlib import Path
from tempfile import TemporaryDirectory


def git(root, *args):
    return subprocess.check_output(["git", *args], cwd=root, timeout=120)


def inventory(root, revision):
    if not (root / ".git").is_dir() or any(
        (p / "lintpile.toml").exists() for p in (root, *root.parents)
    ):
        raise ValueError("Expected a standalone sample root without inherited or project config")
    if git(root, "rev-parse", "HEAD").decode().strip() != revision or git(
        root,
        "status",
        "--porcelain",
        "--ignored",
        "--untracked-files=all",
        "--ignore-submodules=none",
        "-z",
    ):
        raise ValueError("Expected the exact pin and no modified, untracked or ignored files")
    paths = set()
    for entry in git(root, "ls-files", "-v", "-z").decode().split("\0"):
        if entry:
            if not entry.startswith("H "):
                raise ValueError("Expected a full checkout, not sparse or unmerged files")
            paths.add(entry[2:])
    if not paths:
        raise ValueError("Empty sample")
    return paths


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def record_ids(diagnostics):
    # Fingerprints alone miss changes to confidence, spans, messages and fixes.
    return list(map(digest, diagnostics))


def delta(before, after):
    return {
        "added": dict(after - before),
        "removed": dict(before - after),
        "retained": (before & after).total(),
    }


def review(diagnostics, ids, per_rule):
    # Spread review across files rather than letting one generated file fill a sample.
    groups = defaultdict(dict)
    for i, d in enumerate(diagnostics):
        path = d["location"]["path"]
        files = groups[d["rule_id"]]
        key = ids[i]
        if path not in files or key < files[path]["id"]:
            files[path] = {
                "id": key,
                "index": i,
                "location": d["location"],
                "message": d["message"],
                "label": None,
            }
    return {
        rule: sorted(files.values(), key=lambda row: row["id"])[:per_rule]
        for rule, files in sorted(groups.items())
    }


def selection(cache, tracked):
    if cache["version"] != 2:
        raise ValueError("Unsupported inventory cache schema")
    selected = {p: v["text_state"] for p, v in cache["entries"].items()}
    if not selected or not set(selected.values()) <= {
        "Available",
        "Binary",
        "InvalidUtf8",
        "OverLimit",
    }:
        raise ValueError("Missing or unknown text classification")
    return {
        "selected": selected,
        "states": dict(Counter(selected.values())),
        "unselected": sorted(tracked - selected.keys()),
        "extra": sorted(selected.keys() - tracked),
    }


def write(path, data):
    path.write_text(
        json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf8", newline="\n"
    )


def cache_inventory(root, tmp, tracked):
    (cache,) = (Path(tmp) / ".lintpile-cache").glob("*.json")
    paths = selection(json.loads(cache.read_bytes()), tracked)
    missing = paths["unselected"]
    if missing:
        ignored = subprocess.run(
            ["git", "check-ignore", "--no-index", "--stdin", "-z"],
            cwd=root,
            input="".join(p + "\0" for p in missing).encode(),
            stdout=subprocess.PIPE,
            timeout=120,
        )
        if ignored.returncode not in (0, 1):
            ignored.check_returncode()
        paths["git_ignored"] = ignored.stdout.decode().split("\0")[:-1]
    return paths


def run(exe, root, dest, tracked, timeout, per_rule):
    dest.mkdir()
    with exe.open("rb") as stream:
        sha = hashlib.file_digest(stream, "sha256").hexdigest()
    runs = {}
    issues = []
    reference = Counter()
    with TemporaryDirectory(dir=dest) as tmp:
        env = {k: v for k, v in os.environ.items() if not k.startswith("LINTPILE_")}
        env["USERPROFILE"] = tmp  # Lintpile uses this before HOME on all platforms.
        context = json.loads(
            subprocess.check_output([exe, "context"], cwd=root, env=env, timeout=timeout)
        )
        for mode in ("uncached", "fill", "warm"):
            report = dest / f"{mode}.json"
            cmd = [exe, "check", "--shadow", "--format", "json", "--output", report]
            if mode == "uncached":
                cmd.append("--no-cache")
            start = time.monotonic()
            subprocess.run(cmd, cwd=root, env=env, timeout=timeout, check=True)
            elapsed = round((time.monotonic() - start) * 1000)
            data = json.loads(report.read_bytes())
            metrics = data["metrics"]
            findings = data["diagnostics"]
            ids = record_ids(findings)
            write(dest / f"{mode}.ids.json", ids)
            current = Counter(ids)
            runs[mode] = {
                "wall_ms": elapsed,
                **{
                    k: metrics[k]
                    for k in (
                        "files_scanned",
                        "cache_hits",
                        "source_coverage",
                        "total_duration_ms",
                        "diagnostics_suppressed",
                        "enforcement",
                    )
                },
                "findings": len(findings),
            }
            if mode == "uncached":
                reference = current
                write(dest / "review.json", review(findings, ids, per_rule))
                counts = dict(Counter(d["rule_id"] for d in findings))
            else:
                runs[mode]["delta"] = delta(reference, current)
                if current != reference or any(
                    runs[mode][k] != runs["uncached"][k]
                    for k in (
                        "source_coverage",
                        "files_scanned",
                        "diagnostics_suppressed",
                        "enforcement",
                    )
                ):
                    issues.append(f"{mode}: differs from uncached")
            if metrics["cache_hits"] != (metrics["files_scanned"] if mode == "warm" else 0):
                issues.append(f"{mode}: unexpected cache hits")
            del data, findings
            if mode == "fill":
                paths = cache_inventory(root, tmp, tracked)
                write(dest / "inventory.json", paths)
                if len(paths["selected"]) != metrics["files_scanned"] or paths["extra"]:
                    issues.append("cache inventory mismatch")
    return (
        {
            "binary_sha256": sha,
            "context": context,
            "runs": runs,
            "issues": issues,
            "rules": counts,
            "states": paths["states"],
            "unselected": len(paths["unselected"]),
            "extra": len(paths["extra"]),
            "git_ignored": len(paths.get("git_ignored", [])),
        },
        reference,
        paths["selected"],
    )


def markdown(result):
    lines = [
        "# Corpus evaluation",
        "",
        f"Pin `{result['revision']}` - {result['tracked']} tracked paths",
        "",
        "| Binary | Mode | Scanned | Hits | Findings | Wall ms |",
        "|---|---|---:|---:|---:|---:|",
    ]
    for side, info in result["scans"].items():
        for mode, m in info["runs"].items():
            lines.append(
                f"| {side} | {mode} | {m['files_scanned']} | {m['cache_hits']} | {m['findings']} | {m['wall_ms']} |"
            )
    lines.append("")
    for side, info in result["scans"].items():
        cov = info["runs"]["uncached"]["source_coverage"]
        lines.append(
            f"- {side}: {info['states'].get('Available', 0)} text available; {info['unselected']} unselected ({info['git_ignored']} Git-ignored), {info['extra']} extra. Expected sources unavailable: {cov['binary']} binary, {cov['invalid_utf8']} invalid UTF-8, {cov['over_limit']} over limit. Cache checks: {', '.join(info['issues']) or 'consistent'}."
        )
    if (diff := result.get("delta")) is not None:
        lines.append(
            f"- Full records: +{sum(diff['added'].values())} / -{sum(diff['removed'].values())}; {diff['retained']} retained. Context and input checks: {', '.join(result['differences']) or 'consistent'}."
        )
    lines.extend(
        [
            "",
            "Single observations, not benchmark estimates. See inventory.json and review.json per binary. No inference of precision, parser success or rule execution from counts.",
            "",
        ]
    )
    return "\n".join(lines)


def evaluate(root, revision, output, binaries, timeout, per_rule):
    if output.is_relative_to(root) or any(
        k in os.environ for k in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE")
    ):
        raise ValueError("Use an external output directory and no Git path overrides")
    tracked = inventory(root, revision)
    output.mkdir(parents=True)
    scans = {}
    result = {"revision": revision, "tracked": len(tracked), "scans": scans, "differences": []}
    previous = None
    for side, exe in binaries.items():
        info, current, paths = run(exe, root, output / side, tracked, timeout, per_rule)
        if inventory(root, revision) != tracked:
            raise ValueError("Sample changed during evaluation")
        scans[side] = info
        if previous is not None:
            old, old_paths = previous
            result["delta"] = delta(old, current)
            base = scans["base"]
            if old_paths != paths:
                result["differences"].append("selection or text states changed")
            if base["context"] != info["context"]:
                result["differences"].append("context changed")
            if (
                base["runs"]["uncached"]["source_coverage"]
                != info["runs"]["uncached"]["source_coverage"]
            ):
                result["differences"].append("source coverage changed")
        previous = current, paths
    write(output / "evaluation.json", result)
    (output / "evaluation.md").write_text(markdown(result), encoding="utf8", newline="\n")
    return int(bool(result["differences"] or any(info["issues"] for info in scans.values())))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("revision")
    parser.add_argument("output", type=Path)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--base", type=Path)
    parser.add_argument("--timeout", type=int, default=600, help="Seconds per CLI invocation")
    parser.add_argument(
        "--per-rule", type=int, default=3, help="Review sites per rule, distinct files"
    )
    args = parser.parse_args()
    if min(args.timeout, args.per_rule) < 1:
        parser.error("Timeout and sample size must be positive")
    binaries = {}
    try:
        if args.base:
            binaries["base"] = args.base.resolve(strict=True)
        binaries["candidate"] = args.binary.resolve(strict=True)
        return evaluate(
            args.root.resolve(strict=True),
            args.revision,
            args.output.resolve(),
            binaries,
            args.timeout,
            args.per_rule,
        )
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    raise SystemExit(main())
