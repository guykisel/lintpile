"""Verify a release tag against an independently configured SSH public key."""

import argparse
import os
import re
import subprocess
import tempfile
from pathlib import Path


def verify_tag(tag, commit, public_key, repo="."):
    if not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+(?:-rc\.[1-9][0-9]*)?", tag):
        raise ValueError("Expected a version tag, optionally followed by -rc.N")
    key = public_key.strip().split()
    if len(key) < 2 or key[0] != "ssh-ed25519" or "\n" in public_key.strip():
        raise ValueError("Set LINTPILE_RELEASE_SSH_KEY to one trusted Ed25519 public key")

    def git(*args):
        return subprocess.check_output(["git", *args], cwd=repo, encoding="utf-8").strip()

    oid = git("rev-parse", "--verify", f"refs/tags/{tag}")
    header = git("cat-file", "-p", oid).split("\n\n", 1)[0].splitlines()
    if header[:3] != [f"object {commit}", "type commit", f"tag {tag}"]:
        raise ValueError("Expected an annotated tag with the exact release name and commit")
    with tempfile.TemporaryDirectory() as tmp:
        allowed = Path(tmp) / "allowed_signers"
        allowed.write_text(f'lintpile namespaces="git" {key[0]} {key[1]}\n', encoding="ascii")
        signature = git(
            "-c",
            f"gpg.ssh.allowedSignersFile={allowed.as_posix()}",
            "-c",
            "gpg.minTrustLevel=fully",
            "verify-tag",
            "--format=%(contents:signature)",
            oid,
        )
        if not signature.startswith("-----BEGIN SSH SIGNATURE-----"):
            raise ValueError("Release tags require an SSH signature")
    return oid


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tag")
    parser.add_argument("commit")
    args = parser.parse_args()
    try:
        print(verify_tag(args.tag, args.commit, os.environ.get("LINTPILE_RELEASE_SSH_KEY", "")))
    except (ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Release verification failed: {error}\n")
