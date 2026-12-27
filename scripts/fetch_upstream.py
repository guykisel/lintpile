"""Preview or explicitly fetch locked public crates.io sources for corpus-upstream."""

import argparse
import hashlib
import http.client
import json
import os
import re
import time
from contextlib import closing
from pathlib import Path
from tempfile import TemporaryDirectory

from upstream_corpus import MIB, REGISTRY, Budget, bounded, lock_plan


def download(name, filename, budget):
    # No credentials, registry configuration, redirects, retries or lock-supplied hosts.
    with closing(
        http.client.HTTPSConnection("static.crates.io", timeout=min(15, budget.seconds()))
    ) as conn:
        conn.request(
            "GET",
            f"/crates/{name}/{filename}",
            headers={"User-Agent": "lintpile-upstream (https://github.com/guykisel/lintpile)"},
        )
        with conn.getresponse() as response:
            if response.status != 200:
                raise ValueError("unexpected response")
            # Reserve before reading: even interrupted transfers consume their allowance.
            size = response.length
            if size is None or not 0 < size <= 8 * MIB:
                raise ValueError("unknown or unsupported archive size")
            if size > budget.remaining:
                raise TimeoutError
            budget.remaining -= size
            data = bytearray()
            while len(data) < size:
                budget.seconds()
                chunk = response.read1(min(65536, size - len(data)))
                if not chunk:
                    raise ValueError("short response")
                data.extend(chunk)
            return data


def prepare(pkg, cache, budget, online):
    if pkg["source"] != REGISTRY:
        return "unsupported"
    checksum = pkg.get("checksum")
    if not isinstance(checksum, str) or not re.fullmatch("[0-9a-f]{64}", checksum):
        return "invalid"
    # lock_plan restricts names and versions to single ASCII path components.
    name = pkg["name"]
    path = cache / f"{name}-{pkg['version']}.crate"
    if path.is_symlink():
        return "conflict"
    try:
        local = bounded(path, 8 * MIB)
    except FileNotFoundError:
        if not online:
            return "missing"
    else:
        return "verified" if hashlib.sha256(local).hexdigest() == checksum else "conflict"
    data = download(name, path.name, budget)
    if hashlib.sha256(data).hexdigest() != checksum:
        return "checksum"
    budget.seconds()
    cache.mkdir(mode=0o700, parents=True, exist_ok=True)
    # Same-filesystem link publishes a complete archive without replacing a racing writer.
    with TemporaryDirectory(dir=cache) as tmp:
        staged = Path(tmp) / "archive"
        staged.write_bytes(data)
        os.link(staged, path)
    return "downloaded"


def run(args):
    budget = Budget(time.monotonic() + args.seconds, remaining=args.max_mib * MIB)
    lock_id, packages, targets = lock_plan(args.lock, args.depth)
    if args.download_public is not None and args.download_public != lock_id:
        raise ValueError("lock changed")
    rows = []
    for index, _, _ in targets[: args.limit]:
        try:
            budget.seconds()
            status = prepare(packages[index], args.cache, budget, args.download_public is not None)
        except TimeoutError:
            status = "budget"
        except (OSError, ValueError, http.client.HTTPException):
            status = "failed"
        rows.append({"index": index, "status": status})
        if status == "budget":
            break
    return {"lock": lock_id, "targets": rows, "omitted": len(targets) - len(rows)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lock", required=True, type=Path)
    parser.add_argument(
        "--cache", required=True, type=Path, help="Private archive directory outside the project"
    )
    parser.add_argument(
        "--download-public",
        metavar="LOCK_SHA256",
        help="Confirm this public lock and allow crates.io downloads",
    )
    parser.add_argument("--depth", type=int, default=1)
    parser.add_argument("--limit", type=int, default=64)
    parser.add_argument("--seconds", type=int, default=120)
    parser.add_argument("--max-mib", type=int, default=64)
    args = parser.parse_args()
    if min(args.depth, args.limit, args.seconds, args.max_mib) < 1:
        parser.error("expected positive limits")
    try:
        result = run(args)
    except (OSError, ValueError, TypeError, KeyError, OverflowError, RecursionError):
        parser.exit(2, "Invalid lock or confirmation. Preview the public lock again.\n")
    print(json.dumps(result, sort_keys=True))
    if (
        not result["targets"]
        or result["omitted"]
        or any(row["status"] not in ("verified", "downloaded") for row in result["targets"])
    ):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
