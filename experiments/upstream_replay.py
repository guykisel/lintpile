"""Opt-in public fix-pair probes. See docs/upstream-replay.md. Never build the samples."""

import argparse
import hashlib
import json
import os
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

# (first parent, merged commit), each with a SHA-256 of the single reviewed source file.
# Anchors are one-based inclusive review windows, not whole-file finding expectations.
PAIRS = [
    (
        "bevyengine/bevy",
        15867,
        "crates/bevy_remote/src/http.rs",
        (432, 434),
        (
            "992d17bc7f3a362cd7521b096fe969939e5bbe99",
            "04044acd3c613fea3550c194d8c6dade25aff7ea759a4c3c1694456633e70e8b",
        ),
        (
            "813c75958df8a518353c6b50cb62a27353bbfd51",
            "f26a7a6cf0ae8f122b3b6c7a1e0a3c10bbe84c45ac0d9a2f30f9dd0b38bda83f",
        ),
    ),
    (
        "python/cpython",
        144987,
        "Modules/atexitmodule.c",
        (187, 202),
        (
            "87c4fc1321b8e5dae4db8d2ca9e335276c2ccfc3",
            "8396d552cff21cec90af767f607866e7474b76020617b590f96ad56887a6cdfc",
        ),
        (
            "50c14719fbd47f500dd1a468998201d22475126d",
            "60f5b480a80ee2a17a8a684cbcb2fc03ff35e3172bf15087b3368ebb8121aa8e",
        ),
    ),
    (
        "python/cpython",
        148657,
        "Modules/_zstd/decompressor.c",
        (109, 119),
        (
            "a86234ea853431bd3eae014bb3eef71227aeab27",
            "fef2e704576669a5a4d2467eff326197cc960a40ae3add8fdc164834a0d4dd57",
        ),
        (
            "446edda20919447fdc8b5a43f2f2ae686df82e6a",
            "e56051b4c73db74afcdd175b2475a8ffedf369df51c4fab8a416f1b7e7f617db",
        ),
    ),
]


def source(repo, path, pin):
    rev, expected = pin
    data = subprocess.check_output(
        [
            "gh",
            "api",
            "--hostname",
            "github.com",
            f"repos/{repo}/contents/{path}?ref={rev}",
            "-H",
            "Accept: application/vnd.github.raw+json",
        ],
        timeout=60,
    )
    if hashlib.sha256(data).hexdigest() != expected:
        raise ValueError(f"Unexpected bytes for {repo}@{rev}:{path}")
    return data


def parse_errors(data, language):
    # An independent invocation of the same parser family, not a compiler verdict.
    proc = subprocess.run(
        ["ast-grep", "run", "--lang", language, "--kind", "ERROR", "--stdin", "--json=compact"],
        input=data,
        stdout=subprocess.PIPE,
        timeout=30,
    )
    if proc.returncode not in (0, 1):
        proc.check_returncode()
    return [
        (m["range"]["start"]["line"] + 1, m["range"]["end"]["line"] + 1)
        for m in json.loads(proc.stdout)
    ]


def scan(binary, path, data, window):
    low, high = window
    errors = parse_errors(data, "rust" if path.endswith(".rs") else "c")
    if any(start <= high and end >= low for start, end in errors):
        raise ValueError(f"Parser recovery at {path}:{window}")
    with TemporaryDirectory() as tmp:
        root = Path(tmp)
        if any((parent / "lintpile.toml").exists() for parent in root.parents):
            raise ValueError("Choose a temporary directory outside any configured workspace")
        file = root / path
        file.parent.mkdir(parents=True)
        file.write_bytes(data)
        env = {k: v for k, v in os.environ.items() if not k.startswith(("LINTPILE_", "GIT_"))}
        result = json.loads(
            subprocess.check_output(
                [binary, "check", "--no-cache", "--shadow", "--format", "json"],
                cwd=root,
                env=env,
                timeout=30,
            )
        )
        if file.read_bytes() != data:
            raise ValueError("Source changed during replay")
    metrics = result["metrics"]
    coverage = metrics["source_coverage"]
    if metrics["files_scanned"] != 1 or any(
        coverage[k] for k in ("binary", "invalid_utf8", "over_limit")
    ):
        raise ValueError(f"Incomplete scan of {path}")
    findings = result["diagnostics"]
    site = [
        d for d in findings if low <= (d["location"].get("line_col") or {}).get("line", 0) <= high
    ]
    return {"error_ranges": errors, "all_records": len(findings), "site": site}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="Trusted local Lintpile release executable")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    for repo, pr, path, window, parent, fix in PAIRS:
        before = scan(binary, path, source(repo, path, parent), window)
        after = scan(binary, path, source(repo, path, fix), window)
        print(
            json.dumps(
                {
                    "repo": repo,
                    "pr": pr,
                    "path": path,
                    "lines": window,
                    "parent": parent[0],
                    "fix": fix[0],
                    "before": before,
                    "after": after,
                }
            )
        )
        # Require a known detection and its quiet counterpart. Do not enshrine misses.
        if (repo, pr) == ("bevyengine/bevy", 15867):
            (hit,) = before["site"]
            if (
                hit["rule_id"] != "smells/rust-dbg-macro"
                or hit["confidence"] != "high"
                or hit["location"]["line_col"] != {"line": 433, "column": 9}
                or hit["location"]["span"] != {"start": 13455, "end": 13480}
                or hit.get("fix")
                or after["site"]
            ):
                raise ValueError("Unexpected Bevy positive/negative control")


if __name__ == "__main__":
    main()
