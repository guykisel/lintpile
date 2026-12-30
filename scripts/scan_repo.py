"""Sync a Git sample into a dedicated cache and run the local Lintpile CLI."""

import argparse
import os
import re
import subprocess
import sys
from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.parse import urlsplit

from setup_corpus import CACHE, ROOT, git


def repository(value: str) -> str:
    if re.fullmatch(r"[\w-]+/[\w.-]+", value) and value.split("/")[1] not in {".", ".."}:
        return f"https://github.com/{value.removesuffix('.git')}.git"
    url = urlsplit(value)
    if (
        url.scheme == "https"
        and url.hostname
        and url.path.strip("/")
        and url.username is None
        and not url.query
        and not url.fragment
    ):
        return value
    raise argparse.ArgumentTypeError("Use owner/repo or an HTTPS Git URL without credentials")


def fetch(root: Path, ref: str) -> str:
    if not ref or ref.startswith(("-", "+", "^")) or any(c in ref for c in ":*"):
        raise ValueError("Expected a single Git branch, tag or commit")
    git(
        root, "fetch", "--quiet", "--depth=1", "--no-tags", "--no-recurse-submodules", "origin", ref
    )
    revision = git(root, "rev-parse", "--verify", "FETCH_HEAD^{commit}")
    git(root, "checkout", "--quiet", "--detach", revision)
    return revision


def checkout_path(cache: Path, url: str) -> Path:
    return cache / sha256(url.encode()).hexdigest()[:20]


def sync(cache: Path, url: str, ref: str) -> tuple[Path, str]:
    cache.mkdir(parents=True, exist_ok=True)
    root = checkout_path(cache, url)
    if root.exists():
        if root.is_symlink() or not (root / ".git").is_dir():
            raise ValueError(f"Expected a standalone Git checkout at {root}")
        if git(root, "config", "--get", "remote.origin.url") != url:
            raise ValueError(f"Unexpected origin at {root}")
        if git(root, "status", "--porcelain", "--ignored"):
            raise ValueError(f"Refusing to update modified sample at {root}")
        revision = fetch(root, ref)
    else:
        with TemporaryDirectory(dir=cache) as temp:
            staging = Path(temp) / "source"
            git(Path(temp), "init", "--quiet", "source")
            git(staging, "config", "core.autocrlf", "false")
            git(staging, "config", "core.eol", "lf")
            git(staging, "remote", "add", "origin", url)
            revision = fetch(staging, ref)
            staging.rename(root)
    return root, revision


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repo", type=repository, help="GitHub owner/repo or HTTPS Git URL")
    parser.add_argument(
        "--ref", default="HEAD", help="Branch, tag or commit (default: remote HEAD)"
    )
    parser.add_argument(
        "--format", choices=["human", "json", "agent", "sarif", "github"], default="human"
    )
    parser.add_argument("--strict", action="store_true", help="Apply Lintpile's failure policy")
    args = parser.parse_args()
    if "LINTPILE_CONFIG" in os.environ:
        parser.error("Unset LINTPILE_CONFIG so the scan stays rooted in the sample checkout")
    try:
        subprocess.run(
            ["cargo", "build", "--quiet", "--locked", "-p", "lintpile-cli"], cwd=ROOT, check=True
        )
        target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
        exe = target / "debug" / ("lintpile.exe" if os.name == "nt" else "lintpile")
        root, revision = sync(CACHE.parent / "repos-v1", args.repo, args.ref)
        print(f"{args.repo} @ {revision}\n{root}", file=sys.stderr)
        # Config discovery sets the scan root to the config's parent.
        if not (root / "lintpile.toml").is_file() and any(
            (parent / "lintpile.toml").is_file() for parent in root.parents
        ):
            raise ValueError("A parent lintpile.toml would redirect this scan outside the sample")
        command = [exe, "check", "--no-cache", "--no-telemetry", "--format", args.format]
        if args.format == "human":
            command.append("--stats")
        if not args.strict:
            command.append("--shadow")
        return subprocess.run(command, cwd=root).returncode
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(2, f"Repository scan failed: {error}\n")


if __name__ == "__main__":
    sys.exit(main())
