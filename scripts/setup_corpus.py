"""Install revision-pinned, source-only Lintpile samples. Requires Python 3.11+."""

import argparse
import os
import subprocess
import tomllib
from pathlib import Path
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
CACHE = Path.home() / ".lintpile-corpus" / "source-v1"


def git(root: Path, *args: str, stdin: str = "") -> str:
    # A hook can point even `git init` at the caller instead of the sample.
    for name in (
        "GIT_DIR",
        "GIT_COMMON_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_CONFIG",
        "GIT_SHALLOW_FILE",
    ):
        if name in os.environ:
            raise ValueError(f"Unset {name} before operating on a sample repository")
    result = subprocess.run(
        ["git", *args],
        cwd=root,
        env={**os.environ, "GIT_TERMINAL_PROMPT": "0", "GIT_LFS_SKIP_SMUDGE": "1"},
        input=stdin.encode("utf-8"),
        stdout=subprocess.PIPE,
        check=True,
    )
    return result.stdout.decode("utf-8", errors="replace").rstrip("\r\n")


def validate(root: Path, url: str, revision: str, patterns: list[str]) -> None:
    if not (root / ".git").is_dir() or root.is_symlink():
        raise ValueError(f"Expected a standalone sample checkout in {root}")
    if git(root, "config", "--get", "remote.origin.url") != url:
        raise ValueError(f"Unexpected origin in {root}")
    if git(root, "rev-parse", "HEAD") != revision:
        raise ValueError(f"Unexpected revision in {root}")
    if git(root, "sparse-checkout", "list").splitlines() != patterns:
        raise ValueError(f"Sparse paths differ in {root}")
    if git(root, "status", "--porcelain"):
        raise ValueError(f"Modified checkout in {root}")


def install(cache: Path, name: str, source: dict) -> None:
    if not name or name in {".", ".."} or Path(name).name != name:
        raise ValueError("Expected a single checkout directory name")
    revision = source["rev"]
    if len(revision) != 40 or any(c not in "0123456789abcdef" for c in revision):
        raise ValueError(f"Expected a pinned commit for {name}")
    url = f"https://github.com/{source['repo']}.git"
    patterns = source["patterns"]
    dest = cache / name
    if dest.exists():
        validate(dest, url, revision, patterns)
    else:
        cache.mkdir(parents=True, exist_ok=True)
        # A failed install must not leave a checkout that looks ready.
        with TemporaryDirectory(dir=cache, prefix=f".{name}-") as temp:
            staging = Path(temp) / "source"
            git(
                Path(temp),
                "clone",
                "--quiet",
                "-c",
                "core.autocrlf=false",
                "-c",
                "core.eol=lf",
                "--filter=blob:none",
                "--no-checkout",
                "--depth=1",
                f"--revision={revision}",
                url,
                "source",
            )
            git(
                staging,
                "sparse-checkout",
                "set",
                "--no-cone",
                "--stdin",
                stdin="\n".join(patterns) + "\n",
            )
            git(staging, "checkout", "--quiet", "--detach", revision)
            validate(staging, url, revision, patterns)
            staging.rename(dest)
    print(name, revision)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--include-lyra", action="store_true", help="Add licensed Unreal sources")
    mode.add_argument("--problems-only", action="store_true", help="Install known-problem inputs")
    mode.add_argument("--games-only", action="store_true", help="Install game and asset samples")
    mode.add_argument(
        "--media-only", action="store_true", help="Install editorial and VFX fixtures"
    )
    mode.add_argument("--text-only", action="store_true", help="Install Unicode and string data")
    args = parser.parse_args()
    groups = {"samples"}
    if args.problems_only:
        groups = {"problems"}
    elif args.games_only:
        groups = {"games"}
    elif args.media_only:
        groups = {"media"}
    elif args.text_only:
        groups = {"text"}
    elif args.include_lyra:
        groups.add("lyra")

    try:
        catalog = "game-sources.toml" if args.games_only else "sources.toml"
        sources = tomllib.loads((ROOT / "corpus" / catalog).read_text(encoding="utf-8"))
        for name, source in sources.items():
            if source["group"] in groups:
                install(CACHE, name, source)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Corpus setup failed: {error}\n")


if __name__ == "__main__":
    main()
