"""Check the repository's guide index offline, not arbitrary Markdown."""

import re
import sys
from collections.abc import Iterator
from pathlib import Path


def prose(path: Path) -> Iterator[tuple[int, str]]:
    """Skip top-level fenced examples, including longer fences around shorter ones."""
    fence = ""
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        marker = re.match(r" {0,3}(`{3,}|~{3,})(.*)", line)
        if marker:
            run, info = marker.groups()
            if fence:
                if run.startswith(fence) and not info.strip(" \t"):
                    fence = ""
            elif run[0] == "~" or "`" not in info:
                fence = run
            continue
        if not fence:
            yield number, line


def check(root: Path) -> Iterator[str]:
    docs = root / "docs"
    readme = root / "README.md"
    index = docs / "README.md"
    if docs.is_symlink() or readme.is_symlink() or index.is_symlink():
        yield "Expected local docs directory and README files, not symlinks"
        return
    if not any("](docs/README.md)" in line for _, line in prose(readme)):
        yield "README.md: link to docs/README.md"

    # Compare exact spelling even on Windows. Never open a path supplied by a link.
    guides = {p.name: p for p in docs.glob("*.md") if not p.is_symlink() and p.is_file()}
    found = False
    for number, line in prose(index):
        where = f"docs/README.md:{number}"
        links = re.findall(r"\]\(([^()\n]+)\)", line)
        if len(links) != line.count("]("):
            yield f"{where}: use simple inline links"
        for link in links:
            found = True
            name, fragment, section = link.partition("#")
            if name not in guides:
                yield f"{where}: no local guide for {link!r}"
            elif fragment and not any(
                heading[1].lower().replace(" ", "-") == section
                for _, text in prose(guides[name])
                if (heading := re.fullmatch(r"## ([A-Za-z0-9 -]+)", text))
            ):
                yield f"{where}: no plain section heading for {link!r}"
    if not found:
        yield "docs/README.md: expected local guide links"


if __name__ == "__main__":
    errors = list(check(Path(__file__).resolve().parents[1]))
    for error in errors:
        print(error, file=sys.stderr)
    sys.exit(int(bool(errors)))
