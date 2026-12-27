"""Shrink a reviewed, single-line YAML rule disagreement on trusted synthetic input."""

import argparse
import json
import re
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory


def fires(cli, root, fixture, rule, line, assertion):
    """Accept only the exact one-assertion contract, never an arbitrary exit 1."""
    run = subprocess.run(
        [cli, "test-rules", "fixtures"],
        cwd=root,
        capture_output=True,
        timeout=10,
        text=True,
        encoding="utf-8",
    )
    summary = (
        "Rule tests: 1 fixture(s), 1 assertion(s), 0 transformation(s), "
        f"0 unchanged check(s), {run.returncode} failure(s).\n"
    )
    if run.stdout == summary:
        if run.returncode == 0 and not run.stderr:
            return assertion == "ruleid"
        failure = f"FAIL {fixture}:{line}: expected `{assertion}: {rule}` on line {line}, but "
        failure += f"rule `{rule}` fired\n" if assertion == "ok" else "found []\n"
        if run.returncode == 1 and run.stderr == failure:
            return assertion == "ok"
    raise ValueError(
        "Unexpected test-rules output; check registration, other findings and CLI version"
    )


def unannotated_fires(cli, root, source, rule, line):
    # test-rules needs a directive. Use check on the same pack-relative basename
    # to observe the original syntax, including adjacency to preceding comments.
    run = subprocess.run(
        [cli, "check", "--shadow", "--no-cache", "--format", "json", "--", source.name],
        cwd=root,
        capture_output=True,
        timeout=10,
    )
    if run.returncode or run.stderr:
        raise ValueError("Could not check unannotated source")
    try:
        report = json.loads(run.stdout)
        metrics = report["metrics"]
        coverage = metrics["source_coverage"]
        if metrics["files_scanned"] != 1 or any(
            coverage[k] != 0 for k in ("binary", "invalid_utf8", "over_limit")
        ):
            raise ValueError("Incomplete unannotated source scan")
        return any(
            d["rule_id"] == rule
            and d["location"]["path"] == source.name
            and d["location"]["line_col"]["line"] == line
            for d in report["diagnostics"]
        )
    except (KeyError, TypeError, json.JSONDecodeError) as error:
        raise ValueError("Unexpected unannotated check report") from error


def shrink(indices, preserves, budget):
    """Try deleting large contiguous groups first, then individual context lines."""
    width = len(indices)
    while width and budget:
        start = 0
        while start < len(indices) and budget:
            candidate = indices[:start] + indices[start + width :]
            budget -= 1
            if preserves(candidate):
                indices = candidate
            else:
                start += width
        width //= 2
    return indices


def reduce_fixture(source, line, rule, expected, reference, comparison, output, budget=32):
    if not re.fullmatch(r"[A-Za-z0-9_./-]+", rule) or expected not in ("ok", "ruleid"):
        raise ValueError("Supply one rule ID and either ok or ruleid")
    comment = {".py": "#", ".ts": "//", ".js": "//", ".cpp": "//", ".hpp": "//"}.get(source.suffix)
    if not comment or output.name != source.name:
        raise ValueError("Keep the same fixture name (.py, .ts, .js, .cpp or .hpp)")
    if output.exists():
        raise FileExistsError("Use a new output path")
    with source.open("rb") as seed:
        data = seed.read(65537)
    if len(data) > 65536 or not 0 <= budget <= 128:
        raise ValueError("Use at most 64 KiB and 0 to 128 deletion attempts")
    text = data.decode("utf-8")
    if re.search(
        r"(?m)^[ \t]*(?://|#|--|/\*).*(?:lintpile-target|ruleid|ok|lintpile-exact):", text
    ):
        raise ValueError("Start with an unannotated source")
    lines = data.splitlines(keepends=True)
    anchor = line - 1
    if (
        b"\r" in data.replace(b"\r\n", b"")
        or not 0 <= anchor < len(lines)
        or not lines[anchor].strip()
    ):
        raise ValueError("Select a nonblank line (1-based) in LF or CRLF text")

    with TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "lintpile.toml").write_text(
            '[workspace]\nvcs="none"\n[targets]\nunreal="5.5"\n'
            '[linters.yaml]\nuse_builtins=false\nrule_dirs=["rules"]\n',
            encoding="utf-8",
        )
        (root / "rules").mkdir()
        (root / "fixtures").mkdir()
        fixture = root / "fixtures" / source.name
        plain = root / source.name
        sides = [
            (cli.resolve(strict=True), yaml.read_bytes()) for cli, yaml in (reference, comparison)
        ]

        def distinguishes(context, assertion="ok"):
            # ok checks registration even on the silent side. Keep the anchor by index,
            # not by spelling: identical calls elsewhere must not replace it.
            before = sum(i < anchor for i in context)
            parts = [lines[i] for i in context]
            newline = b"\r\n" if lines[anchor].endswith(b"\r\n") else b"\n"
            parts.insert(before, lines[anchor])
            plain.write_bytes(b"".join(parts))
            parts.insert(before, f"{comment} {assertion}: {rule}".encode() + newline)
            fixture.write_bytes(b"".join(parts))
            results = []
            raw = []
            for cli, rules in sides:
                (root / "rules/probe.yaml").write_bytes(rules)
                results.append(fires(cli, root, source.name, rule, before + 2, assertion))
                raw.append(unannotated_fires(cli, root, plain, rule, before + 1))
            return raw == results == [expected == "ruleid", expected == "ok"]

        context = [i for i in range(len(lines)) if i != anchor]
        if not distinguishes(context):
            raise ValueError("Seed does not distinguish the two sides in the requested direction")
        kept = shrink(context, distinguishes, budget)
        if not distinguishes(kept, expected):
            raise ValueError("Final fixture did not replay")
        with output.open("xb") as dest:
            dest.write(fixture.read_bytes())
        return len(context) - len(kept)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("line", type=int)
    parser.add_argument("rule")
    parser.add_argument("expected", choices=["ok", "ruleid"], help="Reviewed reference behavior")
    parser.add_argument("output", type=Path)
    for side in ("reference", "comparison"):
        parser.add_argument(f"--{side}", type=Path, nargs=2, metavar=("CLI", "YAML"), required=True)
    parser.add_argument("--budget", type=int, default=32)
    try:
        removed = reduce_fixture(**vars(parser.parse_args()))
    except (OSError, ValueError, subprocess.TimeoutExpired) as error:
        parser.exit(1, f"No verified fixture: {error}\n")
    print(f"Replayed both sides; removed {removed} context line(s). Review syntax and semantics.")
