"""Check a final loose-file ZIP against a reviewed target policy. Never extract it."""

import argparse
import hashlib
import io
import json
import re
import stat
import struct
import subprocess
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


MAX_BYTES = 512 * 1024**2
MAX_ENTRIES = 10_000


def measure(stream, size):
    # The caller bounds the complete inventory before any payload reads.
    digest = hashlib.sha256()
    count = 0
    while chunk := stream.read(min(65536, size + 1 - count)):
        count += len(chunk)
        if count > size:
            raise Incomplete
        digest.update(chunk)
    if count != size:
        raise Incomplete
    return {"complete": {"size": count, "sha256": digest.hexdigest()}}


def payload_check(verifier: Path, record: Path, target, revision, selection, actual):
    required, approved = selection
    if not verifier.is_absolute() or not revision or len(approved) > MAX_ENTRIES:
        raise Incomplete
    with record.open("rb") as source:
        data = source.read(4 * 1024**2 + 1)
    if len(data) > 4 * 1024**2:
        raise Incomplete
    request = json.dumps(
        {
            "target": target,
            "revision": revision,
            "record": tomllib.loads(data.decode()),
            "required": sorted(required),
            "optional": sorted(approved - required),
            "actual": actual,
        },
        allow_nan=False,
    ).encode()
    if len(request) > 8 * 1024**2:
        raise Incomplete
    # Only the operator selects the trusted executable. No paths or hashes in arguments.
    result = subprocess.run([verifier], input=request, capture_output=True, timeout=30)
    lines = result.stdout.decode("ascii").splitlines()
    if (
        result.returncode not in (0, 1, 2)
        or len(lines) < 2
        or lines[0] != f"lintpile.payload.v1 status={result.returncode}"
        or not all(re.fullmatch(r"[A-Za-z]+=[0-9]+", line) for line in lines[1:])
    ):
        raise Incomplete
    print(*lines[1:])
    return result.returncode


def check_snapshot(
    snapshot: dict[str, bytes | None], policy_file, record, target, revision, verifier
):
    """Consumer adapter: use only the immutable bytes in this complete snapshot.

    None marks an unavailable entry. Return (status, verified bytes or None).
    Input errors and exceptions never authorize delivery.
    """
    selection = policy(policy_file, target)
    if len(snapshot) > MAX_ENTRIES:
        raise Incomplete
    snapshot = dict(snapshot)
    paths(list(snapshot))
    remaining = MAX_BYTES
    actual = []
    for path, data in snapshot.items():
        if data is None:
            observation = "unavailable"
        elif type(data) is not bytes:
            raise Incomplete
        elif len(data) > remaining:
            observation = "budget_exceeded"
        else:
            remaining -= len(data)
            observation = measure(io.BytesIO(data), len(data))
        actual.append((path, observation))
    status = payload_check(verifier, record, target, revision, selection, actual)
    return status, snapshot if status == 0 else None


def validated_files(entries):
    files = []
    directories = []
    if len(entries) > MAX_ENTRIES or sum(i.file_size for i in entries) > MAX_BYTES:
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
    return set(files)


def inventory(stream, sha256, measurements=None):
    if hashlib.file_digest(stream, "sha256").hexdigest() != sha256:
        raise Incomplete
    stream.seek(0)
    with zipfile.ZipFile(stream) as archive:
        entries = archive.infolist()
        files = validated_files(entries)
        if measurements is None:
            if archive.testzip() is not None:
                raise Incomplete
        else:
            # Drain each entry through the CRC-checking reader on the pinned handle.
            for item in entries:
                with archive.open(item) as member:
                    observation = measure(member, item.file_size)
                if not item.is_dir():
                    measurements.append((item.filename, observation))
    return files


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("policy", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--target", required=True)
    parser.add_argument("--sha256", required=True, help="Expected digest from the packaging job")
    parser.add_argument("--payloads", type=Path, help="Independent producer TOML record")
    parser.add_argument("--revision", help="Expected producer revision")
    parser.add_argument(
        "--verifier", type=Path, help="Absolute path of trusted verify_payloads binary"
    )
    args = parser.parse_args(argv)
    try:
        required, approved = policy(args.policy, args.target)
        options = (args.payloads, args.revision, args.verifier)
        if any(x is not None for x in options) and not all(options):
            raise Incomplete
        measurements = [] if args.payloads else None
        with args.archive.open("rb") as stream:
            actual = inventory(stream, args.sha256, measurements)
        if measurements is not None:
            return payload_check(
                args.verifier,
                args.payloads,
                args.target,
                args.revision,
                (required, approved),
                measurements,
            )
    except (
        Incomplete,
        TypeError,
        RecursionError,
        subprocess.SubprocessError,
        OSError,
        ValueError,
        EOFError,
        RuntimeError,
        struct.error,
        zipfile.BadZipFile,
        zlib.error,
    ):
        print(
            "Inventory unverified: check target policy, artifact identity, payload record and ZIP support",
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
