"""Offline consumer check for two trusted builds straddling Tick utility support."""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

CHECK = (
    "check",
    "--vcs",
    "none",
    "--no-cache",
    "--strict-rule-ids",
    "--require-source",
    "--format",
    "json",
)
POLICY = b"[policy]\nfail_on_categories = []\n"
UPGRADE = POLICY + b'[linters.yaml]\nrule_dirs = ["custom"]\nrequired_rule_dirs = ["custom"]\n'
RULE = b"""id: project/tick-flush
language: Cpp
severity: warning
message: Review this flush
rule:
  matches:
    lintpile-unreal-tick-call:
      CALLEE: {regex: '^FlushAsyncLoading$'}
lintpile:
  triggers: [FlushAsyncLoading]
"""


def snapshot(project):
    return {p.relative_to(project): p.read_bytes() for p in project.rglob("*") if p.is_file()}


def install(source, digest, exe):
    shutil.copy2(source, exe)
    with exe.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    if actual != digest.lower():
        raise ValueError(f"Unexpected executable digest: {actual}")


def restore_policy(path):
    if path.read_bytes() != UPGRADE:
        raise ValueError("Policy changed since upgrade; reconcile edits before restoring")
    path.write_bytes(POLICY)


def rehearse(root, prior, candidate):
    project = root / "game project"
    project.mkdir()
    exe = root / "tool bin" / ("lintpile.exe" if os.name == "nt" else "lintpile")
    exe.parent.mkdir()
    env = {key: os.environ[key] for key in ("SystemRoot", "WINDIR") if key in os.environ}
    env.update(
        PATH=str(exe.parent), HOME=str(root), USERPROFILE=str(root), TEMP=str(root), TMP=str(root)
    )

    def run(*args, status=0, error=None):
        before = snapshot(project)
        result = subprocess.run(
            [exe, *args], cwd=project, env=env, capture_output=True, encoding="utf-8", timeout=30
        )
        if snapshot(project) != before:
            raise ValueError(f"Project files changed during {args}")
        if result.returncode != status or (error and error not in result.stderr):
            raise ValueError(f"{args}: exit {result.returncode}: {result.stderr}")
        return result.stdout

    def check(name, status, expected=None):
        report = json.loads(run(*CHECK, name, status=status))
        metrics = report["metrics"]
        if metrics["files_scanned"] != 1 or metrics["enforcement"] != (
            "block" if status else "pass"
        ):
            raise ValueError(f"Unexpected coverage or enforcement for {name}")
        hits = report["diagnostics"]
        if expected is None:
            if hits:
                raise ValueError(f"Expected quiet input: {hits}")
            return
        rule, call = expected
        if len(hits) != 1:
            raise ValueError(f"Expected one {rule} in {name}, got {hits}")
        hit = hits[0]
        loc = hit["location"]
        start = (project / name).read_bytes().index(call)
        if (
            hit["rule_id"] != rule
            or loc["path"] != name
            or loc["line_col"] != {"line": 2, "column": 5}
            or loc["span"] != {"start": start, "end": start + len(call)}
        ):
            raise ValueError(f"Wrong finding: {hit}")
        return hit

    def controls():
        hit = check("game tool.py", 1, ("smells/python-breakpoint", b"breakpoint()"))
        if not hit or "Remove interactive `breakpoint()` calls" not in hit["hint"]["message"]:
            raise ValueError("Missing debugger remedy")
        check("clean tool.py", 0)

    policy = project / "lintpile.toml"
    policy.write_bytes(POLICY)
    (project / "game tool.py").write_bytes(b"def test():\n    breakpoint()\n")
    (project / "clean tool.py").write_bytes(b"def test():\n    return 1\n")
    data = project / "level.bin"
    data.write_bytes(b"\x00\xff")
    install(*prior, exe)
    controls()
    install(*candidate, exe)
    controls()
    print("Compatible upgrade passed")

    policy.write_bytes(UPGRADE)
    cpp = project / "frame.cpp"
    cpp.write_bytes(
        b"void A::Tick(float dt) {\n    ::FlushAsyncLoading();\n}\n"
        b"void A::BeginPlay() { ::FlushAsyncLoading(); }\n"
    )
    run(*CHECK, cpp.name, status=2, error="missing required YAML rule directory 'custom'")
    pack = project / "custom"
    pack.mkdir()
    (pack / "rule.yaml").write_bytes(RULE)
    tick = ("project/tick-flush", b"::FlushAsyncLoading()")
    check(cpp.name, 0, tick)

    data.write_bytes(b"\x00\xffuser edit")
    expected = snapshot(project)
    install(*prior, exe)
    for args in [("rules", "--format", "json"), (*CHECK, cpp.name)]:
        run(*args, status=2, error='UndefinedUtil("lintpile-unreal-tick-call")')
    print("Missing pack and incompatible rollback rejected")

    restore_policy(policy)
    expected[Path(policy.name)] = POLICY
    controls()
    if snapshot(project) != expected:
        raise ValueError("Recovery did not preserve project bytes")
    print("Paired rollback passed; subsequent edits preserved")

    install(*candidate, exe)
    policy.write_bytes(UPGRADE)
    check(cpp.name, 0, tick)
    print("Retry with required pack passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("prior", "candidate"):
        parser.add_argument("--" + name, required=True, nargs=2, metavar=("EXE", "SHA256"))
    args = parser.parse_args()
    if args.prior[1].lower() == args.candidate[1].lower():
        parser.error("Supply two distinct builds")
    with tempfile.TemporaryDirectory(prefix="lintpile upgrade ") as tmp:
        rehearse(Path(tmp), args.prior, args.candidate)


if __name__ == "__main__":
    main()
