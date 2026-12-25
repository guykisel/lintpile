"""Check Lintpile's diagnostic coordinates on inert, JSON-quoted UTF-8 strings."""

import argparse
import json
import os
import subprocess
import tomllib
from pathlib import Path
from tempfile import TemporaryDirectory

from setup_corpus import CACHE, ROOT


def strings(value):
    if isinstance(value, str):
        yield value
    elif isinstance(value, list):
        for item in value:
            yield from strings(item)
    elif isinstance(value, dict):
        for item in value.values():
            yield from strings(item)


def break_cases(path: Path):
    # The UCD test notation separates hex code points with break/no-break markers.
    for line in path.read_text(encoding="utf-8").splitlines():
        row = line.partition("#")[0].strip()
        if row:
            yield "".join(chr(int(token, 16)) for token in row.split() if token not in {"÷", "×"})


def load_cases():
    blns = json.loads((CACHE / "blns/blns.json").read_bytes())
    breaks = CACHE / "unicode-breaks/unicodetools/data/ucd/17.0.0/auxiliary/GraphemeBreakTest.txt"
    json_dir = CACHE / "json-strings/test_parsing"
    toml_dir = CACHE / "toml-strings/tests/valid/string"
    return {
        "blns": list(strings(blns)),
        "unicode-breaks": list(break_cases(breaks)),
        "json-strings": [
            text
            for path in sorted(json_dir.glob("y_string_*.json"))
            for text in strings(json.loads(path.read_bytes()))
        ],
        "toml-strings": [
            text
            for path in sorted(toml_dir.glob("*.toml"))
            for text in strings(tomllib.loads(path.read_text(encoding="utf-8")))
        ],
    }


def check(exe: Path, root: Path, name: str, cases: list[str], newline: bytes):
    if not cases:
        raise ValueError(f"No test strings in {name}")
    # Place exactly one detectable space after each string. An encoded CR/LF
    # inside a string stays on one physical line. Never evaluate corpus content.
    source = bytearray()
    expected = {}
    for line, value in enumerate(cases, 1):
        prefix = json.dumps(value, ensure_ascii=False)
        source.extend(prefix.encode("utf-8"))
        start = len(source)
        expected[line] = (len(prefix) + 1, {"start": start, "end": start + 1}, prefix + " ")
        source.extend(b" " + newline)

    path = root / "input.txt"
    path.write_bytes(source)
    result = subprocess.run(
        [exe, "check", "--no-cache", "--format", "agent", path.name],
        cwd=root,
        check=True,
        stdout=subprocess.PIPE,
    )
    findings = json.loads(result.stdout)["findings"]
    for finding in findings:
        if finding["rule_id"] != "files/no-trailing-whitespace":
            continue
        line = finding["line"]
        actual = (finding["col"], finding["span"], finding["snippet"])
        if expected.pop(line, None) != actual:
            raise ValueError(f"{name} line {line}: wrong or duplicate diagnostic")
    if expected:
        raise ValueError(
            f"{name}: missing {len(expected)} diagnostics starting at line {min(expected)}"
        )
    if path.read_bytes() != source:
        raise ValueError(f"{name}: check modified its input")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--smoke", action="store_true", help="Run the built-in cases offline")
    args = parser.parse_args()
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    exe = (target / "debug" / ("lintpile.exe" if os.name == "nt" else "lintpile")).resolve()
    if args.smoke:
        groups = {"smoke": ["", "a\né\r\nz", "a🦀b", "e\u0301", "東京", "👩‍💻", "\0", "\t"]}
    else:
        try:
            groups = load_cases()
        except FileNotFoundError:
            parser.exit(1, "Install text inputs with python scripts/setup_corpus.py --text-only\n")
        counts = {name: len(values) for name, values in groups.items()}
        pinned = {"blns": 515, "unicode-breaks": 766, "json-strings": 43, "toml-strings": 27}
        if counts != pinned:
            parser.exit(1, f"Unexpected text corpus sizes {counts}, expected {pinned}\n")
    with TemporaryDirectory(prefix="lintpile text ") as temp:
        root = Path(temp)
        (root / "lintpile.toml").write_bytes(
            b'[workspace]\nvcs = "none"\n[policy]\nshadow = true\n[linters.yaml]\nenabled = false\n'
        )
        for name, cases in groups.items():
            for newline in (b"\n", b"\r\n"):
                check(exe, root, name, cases, newline)
            print(f"{name}: {len(cases)} cases, LF and CRLF passed")


if __name__ == "__main__":
    main()
