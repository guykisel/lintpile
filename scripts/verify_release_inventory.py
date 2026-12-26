"""Check a final loose-file ZIP against a reviewed target policy. Never extract it."""

import argparse
import hashlib
import re
import stat
import struct
import sys
import tomllib
import zipfile
import zlib
from pathlib import Path


class Incomplete(Exception):
    """No membership decision is possible."""


def paths(names):
    # Restrict this adapter to loose assets, not packages requiring an inner inventory.
    parents = set()
    seen = {}
    for name in names:
        if (
            not isinstance(name, str)
            or len(name) > 255
            or not name.lower().endswith((".txt", ".json", ".csv", ".png", ".jpg", ".wav", ".ogg"))
        ):
            raise Incomplete
        parts = name.split("/")
        for i, part in enumerate(parts):
            if not re.fullmatch(r"[a-zA-Z0-9_-][a-zA-Z0-9_.-]*", part) or part.endswith("."):
                raise Incomplete
            if re.fullmatch(r"con|prn|aux|nul|com[0-9]|lpt[0-9]", part.split(".")[0].lower()):
                raise Incomplete
            prefix = "/".join(parts[: i + 1])
            if seen.setdefault(prefix.lower(), prefix) != prefix:
                raise Incomplete
            if i + 1 < len(parts):
                parents.add(prefix)
    if len(set(names)) != len(names) or parents.intersection(names):
        raise Incomplete
    return parents


def policy(path, target):
    with path.open("rb") as stream:
        data = tomllib.load(stream)
    if set(data) != {"target", "required", "optional"} or not target or data["target"] != target:
        raise Incomplete
    required, optional = data["required"], data["optional"]
    if not isinstance(required, list) or not required or not isinstance(optional, list):
        raise Incomplete
    paths(required + optional)
    return set(required), set(required + optional)


def inventory(stream, sha256):
    if hashlib.file_digest(stream, "sha256").hexdigest() != sha256:
        raise Incomplete
    stream.seek(0)
    files = []
    directories = []
    with zipfile.ZipFile(stream) as archive:
        entries = archive.infolist()
        if len(entries) > 10_000 or sum(i.file_size for i in entries) > 512 * 1024**2:
            raise Incomplete
        for item in entries:
            if item.compress_type not in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED):
                raise Incomplete
            kind = stat.S_IFMT(item.external_attr >> 16)
            if item.orig_filename != item.filename or item.flag_bits & 1:
                raise Incomplete
            if item.is_dir():
                if kind not in (0, stat.S_IFDIR) or item.file_size:
                    raise Incomplete
                directories.append(item.filename[:-1])
            else:
                if kind not in (0, stat.S_IFREG) or item.external_attr & 0x10:
                    raise Incomplete
                files.append(item.filename)
        parents = paths(files)
        if len(set(directories)) != len(directories) or not parents.issuperset(directories):
            raise Incomplete
        if archive.testzip() is not None:
            raise Incomplete
    return set(files)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("policy", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--target", required=True)
    parser.add_argument("--sha256", required=True, help="Expected digest from the packaging job")
    args = parser.parse_args(argv)
    try:
        required, approved = policy(args.policy, args.target)
        with args.archive.open("rb") as stream:
            actual = inventory(stream, args.sha256)
    except (
        Incomplete,
        OSError,
        ValueError,
        EOFError,
        RuntimeError,
        struct.error,
        zipfile.BadZipFile,
        zlib.error,
    ):
        print(
            "Inventory unverified: check target policy, artifact identity and ZIP support",
            file=sys.stderr,
        )
        return 2
    missing, unexpected = required - actual, actual - approved
    if missing or unexpected:
        print(
            f"Inventory rejected: missing={len(missing)} unapproved={len(unexpected)}",
            file=sys.stderr,
        )
        return 1
    print(f"Approved ZIP paths: {len(actual)} (not content approval)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
