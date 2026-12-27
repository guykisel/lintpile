"""Exercise Lintpile against a fresh disposable Perforce server."""

import json
import subprocess

from perforce_lab import LINTPILE, workspace


def exercise():
    with workspace(workspace_settings='exclude=["excluded.py"]') as (work, env, p4):
        (work / "base.py").write_text("breakpoint()\n", newline="\n")
        p4("add", "base.py")
        p4("submit", "-d", "base")
        name = "new asset.py"
        (work / name).write_text("breakpoint()\n", newline="\n")
        p4("add", name)

        def check(expected, *args):
            result = subprocess.run(
                [LINTPILE, "check", "--no-cache", "--format", "json", *args],
                cwd=work,
                env=env,
                capture_output=True,
                text=True,
                timeout=30,
            )
            if result.returncode != int(bool(expected)):
                raise RuntimeError((args, result.returncode, result.stdout, result.stderr))
            report = json.loads(result.stdout)
            actual = [(d["location"]["path"], d["rule_id"]) for d in report["diagnostics"]]
            if actual != [(path, "smells/python-breakpoint") for path in expected]:
                raise RuntimeError((args, expected, actual))
            if expected:
                direct = subprocess.run(
                    [LINTPILE, "check", "--vcs", "none", "--format", "json", *reversed(expected)],
                    cwd=work,
                    env={**env, "RAYON_NUM_THREADS": "1"},
                    capture_output=True,
                    text=True,
                    timeout=30,
                )
                other = json.loads(direct.stdout)
                if (
                    direct.returncode != result.returncode
                    or other["diagnostics"] != report["diagnostics"]
                ):
                    raise RuntimeError(("different results for equivalent filesystem inputs", args))
                for field in ("source_coverage", "enforcement"):
                    if other["metrics"][field] != report["metrics"][field]:
                        raise RuntimeError((field, args))
            print("PASS", *args, actual)

        check([name], "--changed")
        check([name], "--staged")
        p4("submit", "-d", "add asset")
        check([], "--changed")
        check([name], "--since", "1")
        check([], "--since", "2")
        p4("edit", "base.py")
        (work / "base.py").write_text("# edited\nbreakpoint()\n", newline="\n")
        check(["base.py"], "--changed")
        p4("submit", "-d", "edit base")
        check(["base.py", name], "--since", "@1")
        check(["base.py"], "--since", "2")
        p4("edit", "base.py")
        p4("change", "-i", data="Change: new\nDescription:\n\tprobe\nFiles:\n\t//depot/base.py\n")
        p4("edit", name)
        check([name], "--changelist", "default")
        check(["base.py"], "--changelist", "4")
        p4("shelve", "-c", "4")
        (work / "base.py").write_text("pass\n", newline="\n")
        check([], "--changelist", "4")
        (work / "base.py").write_text("breakpoint()\n", newline="\n")
        p4("move", "-c", "4", "base.py", "moved asset.py")
        check(["moved asset.py"], "--changelist", "4")
        p4("revert", "-c", "4", "...")
        check([], "--changelist", "4")
        p4("delete", "-c", "4", "base.py")
        check([], "--changelist", "4")
        (work / "added.py").write_text("breakpoint()\n", newline="\n")
        p4("add", "-c", "4", "added.py")
        (work / "excluded.py").write_text("breakpoint()\n", newline="\n")
        p4("add", "-c", "4", "excluded.py")
        check(["added.py"], "--changelist", "4")
        p4("client", "-i", data=f"Client: other\nRoot: {work}\nView:\n\t//depot/... //other/...\n")
        p4("-c", "other", "change", "-i", data="Change: new\nDescription:\n\tforeign\n")
        (work / "added.py").unlink()
        for cl, reason in [
            ("4", "missing mapped"),
            ("3", "expected pending"),
            ("5", "expected pending"),
            ("99", "expected pending"),
        ]:
            failed = subprocess.run(
                [LINTPILE, "check", "--changelist", cl],
                cwd=work,
                env=env,
                capture_output=True,
                text=True,
                timeout=30,
            )
            if failed.returncode != 2 or reason not in failed.stderr:
                raise RuntimeError((cl, failed.returncode, failed.stderr))


if __name__ == "__main__":
    exercise()
