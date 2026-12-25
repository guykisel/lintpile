"""Sample a reviewed public frame and count configuration files. See docs/config-inventory.md."""

import argparse
import hashlib
import http.client
import json
import re
import sys
from collections import Counter
from contextlib import closing
from pathlib import Path

# One recursive response per selected pin. Limit memory on giant trees, and never
# try a checkout, redirect, or per-directory crawl to fill a coverage gap.
MAX_BYTES = 16 * 1024 * 1024
OID = re.compile("[0-9a-f]{40}")
FAMILIES = {
    "ignore": r"\.gitignore",
    "attrs": r"\.gitattributes",
    "editor": r"\.editorconfig",
    "precommit": r"\.pre-commit-config\.ya?ml",
    "hook_manifest": r"\.pre-commit-hooks\.yaml",
    "make": r"(?:GNUmakefile|[Mm]akefile)",
    "npm": r"package\.json",
    "cargo": r"Cargo\.toml",
    "cmake": r"CMakeLists\.txt",
    "docker": r"Dockerfile(?:\..+)?",
    "dockerignore": r"\.dockerignore",
    "pyproject": r"pyproject\.toml",
    "clippy": r"\.?clippy\.toml",
    "clangtidy": r"\.clang-tidy",
    "clangformat": r"\.clang-format",
    "eslint": r"(?:eslint\.config\.[cm]?[jt]s|\.eslintrc(?:\.[a-z]+)?)",
    "dotnet": r"Directory\.Build\.(?:props|targets)",
    "go": r"go\.mod",
    "ruff": r"\.?ruff\.toml",
    "shellcheck": r"\.?shellcheckrc",
    "mise": r"\.?mise\.toml",
    "just": r"\.?[Jj]ustfile",
    "modules": r"\.gitmodules",
    "godot": r"project\.godot",
    "tsconfig": r"tsconfig\.json",
}
NAME = re.compile("|".join(f"(?P<{key}>{pattern})" for key, pattern in FAMILIES.items()))
SECONDARY = set(
    (
        "vendor vendors thirdparty third_party 3rdparty external extern deps dependencies "
        "node_modules examples example samples sample fixtures fixture tests test testdata docs "
        "templates template demo demos generated build dist target"
    ).split()
)


def digest(value):
    return hashlib.sha256(value.encode("utf8")).hexdigest()


def select(frame, seed):
    """Rank once per family so related repositories never enter both partitions."""
    if not isinstance(frame, list):
        raise ValueError
    pins = {}
    for row in frame:
        if not isinstance(row, dict) or set(row) - {"repo", "rev", "family"}:
            raise ValueError
        repo = row["repo"].lower()
        rev = row["rev"]
        family = row.get("family", repo)
        if not (
            re.fullmatch(r"[a-z0-9-]+/[a-z0-9._-]+", repo)
            and repo.split("/")[1] not in (".", "..")
            and OID.fullmatch(rev)
            and isinstance(family, str)
            and family
        ):
            raise ValueError
        if pins.setdefault(repo, (rev, family)) != (rev, family):
            raise ValueError
    families = {}
    for repo, (rev, family) in sorted(pins.items()):
        families.setdefault(family, (repo, rev))
    return [families[f] for f in sorted(families, key=lambda f: (digest(seed + "\0" + f), f))]


def classify(path):
    if path in ("CODEOWNERS", ".github/CODEOWNERS", "docs/CODEOWNERS"):
        return "provider:owners"
    if re.fullmatch(r"\.github/workflows/[^/]+\.ya?ml", path):
        return "provider:actions"
    *dirs, name = path.split("/")
    match = NAME.fullmatch(name)
    if not match:
        return None
    scope = (
        "root"
        if not dirs
        else "secondary"
        if any(d.lower() in SECONDARY for d in dirs)
        else "nested"
    )
    return f"{scope}:{match.lastgroup}"


def unique(items):
    result = dict(items)
    if len(result) != len(items):
        raise ValueError
    return result


def decode(stream):
    data = stream.read(MAX_BYTES + 1)
    if len(data) > MAX_BYTES:
        raise OverflowError
    return json.loads(data.decode("utf8"), object_pairs_hook=unique)


def inventory(response):
    if response.status == 404:
        return "not_found", None
    if response.status != 200:
        return "stopped", None
    tree = decode(response)
    if tree["truncated"] is True:
        return "truncated", None
    if (
        tree["truncated"] is not False
        or not OID.fullmatch(tree["sha"])
        or not isinstance(tree["tree"], list)
    ):
        raise ValueError
    hits = []
    for entry in tree["tree"]:
        if entry["mode"] in ("120000", "160000", "040000"):
            continue
        if entry["mode"] not in ("100644", "100755") or not OID.fullmatch(entry["sha"]):
            raise ValueError
        key = classify(entry["path"])
        if key:
            hits.append([key, entry["sha"]])
    return "complete", {"tree": tree["sha"], "matches": sorted(hits)}


def fetch(repo, rev):
    # No credentials, sample URLs, shell, proxy environment, redirects or retries.
    with closing(http.client.HTTPSConnection("api.github.com", timeout=20)) as conn:
        conn.request(
            "GET",
            f"/repos/{repo}/git/trees/{rev}?recursive=1",
            headers={"User-Agent": "lintpile-config-inventory"},
        )
        with conn.getresponse() as response:
            return inventory(response)


def checked_counts(data, identity):
    # Project onto a fixed vocabulary even on offline replay. Never forward path,
    # owner, filename, remote error, arbitrary cache key or exception text.
    if (
        data["id"] != identity
        or not OID.fullmatch(data["tree"])
        or not isinstance(data["matches"], list)
    ):
        raise ValueError
    counts = Counter()
    for key, oid in data["matches"]:
        scope, kind = key.split(":")
        if not (
            (
                scope in ("root", "secondary", "nested")
                and kind in FAMILIES
                or key in ("provider:actions", "provider:owners")
            )
            and OID.fullmatch(oid)
        ):
            raise ValueError
        counts[key] += 1
    return counts


def survey(pins, cache, budget):
    records = []
    totals = Counter()
    states = Counter()
    extra = 0
    for repo, rev in pins:
        identity = digest(repo + "\0" + rev)
        path = cache / ("v1-" + identity + ".json")
        status = "uncached"
        record = {"id": identity}
        try:
            if path.exists():
                with path.open("rb") as stream:
                    data = decode(stream)
                status = "complete"
            elif budget:
                budget -= 1
                status, data = fetch(repo, rev)
                if status == "stopped":
                    budget = 0
                if status == "complete":
                    data["id"] = identity
                    cache.mkdir(parents=True, exist_ok=True)
                    with path.open("x", encoding="utf8") as stream:
                        json.dump(data, stream, separators=(",", ":"))
            if status == "complete":
                counts = checked_counts(data, identity)
                totals.update(counts.keys())
                extra += any(
                    key.startswith(("nested:", "secondary:"))
                    and "root:" + key.split(":")[1] not in counts
                    for key in counts
                )
                record["counts"] = counts
        except (OSError, http.client.HTTPException):
            budget = 0
            status = "stopped"
        except (
            KeyError,
            ValueError,
            TypeError,
            AttributeError,
            RecursionError,
            OverflowError,
        ) as err:
            status = "oversized" if isinstance(err, OverflowError) else "invalid"
        records.append({**record, "status": status})
        states[status] += 1
    return {
        "selected": len(pins),
        "coverage": states,
        "repositories": totals,
        "extra_family_below_root": extra,
        "records": records,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("frame", type=Path)
    parser.add_argument("cache", type=Path)
    parser.add_argument("--seed", required=True)
    parser.add_argument("--limit", type=int, required=True)
    parser.add_argument("--offset", type=int, default=0)
    parser.add_argument(
        "--fetch", type=int, default=0, help="maximum public requests (default offline)"
    )
    args = parser.parse_args()
    try:
        with args.frame.open("rb") as stream:
            pins = select(decode(stream), args.seed)
        if args.limit < 1 or min(args.fetch, args.offset) < 0 or args.offset >= len(pins):
            raise ValueError
    except (
        OSError,
        ValueError,
        TypeError,
        AttributeError,
        KeyError,
        OverflowError,
        RecursionError,
    ):
        parser.error("invalid frame or selection")
    report = survey(pins[args.offset : args.offset + args.limit], args.cache, args.fetch)
    print(json.dumps(report, sort_keys=True))
    return 0 if report["coverage"]["complete"] == report["selected"] else 1


if __name__ == "__main__":
    sys.exit(main())
