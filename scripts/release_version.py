"""Select stable tags and stamp disposable build trees without resolving dependencies."""

import argparse
import re
import tomllib
from pathlib import Path


def stable(tag: str) -> tuple[int, int, int]:
    if not re.fullmatch(r"v(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", tag):
        raise ValueError(f"Expected stable release tag: {tag}")
    major, minor, patch = tag[1:].split(".")
    return int(major), int(minor), int(patch)


def next_tag(base: str, latest: str) -> str:
    floor = stable(base)
    previous = stable(latest)
    if previous < floor:
        return base
    if previous[:2] != floor[:2]:
        raise ValueError("Workspace release line is behind latest stable")
    major, minor, patch = previous
    return f"v{major}.{minor}.{patch + 1}"


def stamp(root: Path, tag: str) -> None:
    manifest = root / "Cargo.toml"
    source = manifest.read_text(encoding="utf-8")
    old = tomllib.loads(source)["workspace"]["package"]["version"]
    floor = stable(f"v{old}")
    version = stable(tag)
    if version[:2] != floor[:2] or version < floor:
        raise ValueError("Tag outside workspace release line")
    if version == floor:
        return
    new = tag[1:]
    header = f'[workspace.package]\nversion = "{old}"'
    if source.count(header) != 1:
        raise ValueError("Unexpected workspace version declaration")
    lock = root / "Cargo.lock"
    text = lock.read_text(encoding="utf-8")
    expected = tomllib.loads(text)
    for package in expected["package"]:
        if "source" in package:
            continue
        if package["version"] != old:
            raise ValueError("Local package version mismatch")
        package["version"] = new
        prefix = f'[[package]]\nname = "{package["name"]}"\nversion = '
        text = text.replace(f'{prefix}"{old}"', f'{prefix}"{new}"')
    if tomllib.loads(text) != expected:
        raise ValueError("Unexpected lockfile change")
    manifest.write_text(source.replace(header, header.replace(old, new)), encoding="utf-8")
    lock.write_text(text, encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--after")
    mode.add_argument("--stamp")
    args = parser.parse_args()
    if args.after is not None:
        workspace = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["workspace"]
        print(next_tag("v" + workspace["package"]["version"], args.after))
    else:
        stamp(Path.cwd(), args.stamp)
