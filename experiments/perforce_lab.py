"""Opt-in local P4 tools and a disposable, authenticated loopback server."""

import argparse
import hashlib
import os
import platform
import secrets
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.request
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/p4-lab/bin"
EXT = ".exe" if os.name == "nt" else ""
LINTPILE = ROOT / "target/debug" / ("lintpile" + EXT)
# Perforce r26.2 SHA256SUMS. Review both hashes before accepting a new patch build.
RELEASE = {
    "Windows": (
        "bin.ntx64",
        {
            "p4.exe": "e0d1af0145a9c5d51bce2935e05582cba20901e96200361e08fc700c01da3ed1",
            "p4d.exe": "1032f073c581f8da971c0acd51a1c716b959f12238fe64468f1d7ac381b67355",
        },
    ),
    "Linux": (
        "bin.linux26x86_64",
        {
            "p4": "a886f76805cf7c96f628793dea701c375c53ccc2b1992a5f39be5d862d8cc672",
            "p4d": "6ffcf92c95ef9c7a8ee8d75e776f4d940471e68f0ed408aaa2d0e7807f242987",
        },
    ),
}


def verify(path: Path, expected: str):
    if not path.is_file() or path.is_symlink():
        raise RuntimeError(f"Missing regular file {path.name}; run mise run p4-setup")
    with path.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != expected:
            raise RuntimeError(f"Unexpected SHA256 for {path.name}; check the P4 lab pins")


def binaries(*, setup=False):
    system = platform.system()
    if system not in RELEASE or platform.machine().lower() not in ("amd64", "x86_64"):
        raise RuntimeError("P4 lab supports Windows and Linux x86-64")
    directory, pins = RELEASE[system]
    for name, digest in pins.items():
        path = BIN / name
        if setup and not path.exists() and not path.is_symlink():
            BIN.mkdir(parents=True, exist_ok=True)
            url = f"https://ftp.perforce.com/pub/perforce/r26.2/{directory}/{name}"
            with tempfile.TemporaryDirectory(dir=BIN) as staging:
                candidate = Path(staging) / name
                with urllib.request.urlopen(url, timeout=60) as source, candidate.open("xb") as out:
                    shutil.copyfileobj(source, out)
                verify(candidate, digest)
                candidate.chmod(0o755)
                # Publish only verified bytes, never replace an existing file.
                os.link(candidate, path)
        verify(path, digest)


def environment(tmp: Path, port: str) -> dict[str, str]:
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(("P4", "LINTPILE_"))}
    env.pop("PWD", None)
    env.update(
        PATH=os.pathsep.join((str(BIN), str(LINTPILE.parent), env["PATH"])),
        P4PORT=port,
        P4USER="lintpile",
        P4CLIENT="fixture",
        P4CONFIG=f".lab-{secrets.token_hex(12)}",
        P4EXTENSIONS=str(tmp / "no-extensions"),
        P4ENVIRO=str(tmp / "env"),
        P4TICKETS=str(tmp / "tickets"),
        P4TRUST=str(tmp / "trust"),
    )
    return env


def ready(proc, p4, identity):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError("Disposable p4d exited at startup")
        try:
            info = p4("-ztag", "info")
        except subprocess.CalledProcessError:
            time.sleep(0.05)
            continue
        # Recent servers may hide serverRoot before login. Never bootstrap an unknown listener.
        ids = [line for line in info.splitlines() if line.startswith("... ServerID ")]
        if ids != [f"... ServerID {identity}"] or proc.poll() is not None:
            raise RuntimeError("Could not verify disposable server identity")
        return
    raise RuntimeError("Local p4d did not start")


@contextmanager
def workspace(*, workspace_settings=""):
    """Yield (workspace, child environment, checked p4 command) for trusted local tests."""
    binaries()
    with tempfile.TemporaryDirectory(prefix="lintpile-p4-") as directory:
        tmp = Path(directory)
        work = tmp / "work"
        server = tmp / "server"
        work.mkdir()
        server.mkdir()
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = f"127.0.0.1:{sock.getsockname()[1]}"
        env = environment(tmp, port)
        identity = "lab-" + secrets.token_hex(16)
        command = [BIN / ("p4d" + EXT), "-r", server]
        subprocess.run(
            [*command, "-xD", identity],
            cwd=server,
            env=env,
            capture_output=True,
            check=True,
            timeout=15,
        )
        proc = subprocess.Popen(
            [*command, "-p", port, "-L", "log"], cwd=server, env=env, stdout=subprocess.DEVNULL
        )

        def p4(*args, data=None):
            return subprocess.run(
                [BIN / ("p4" + EXT), "-p", port, *args],
                env=env,
                cwd=work,
                input=data,
                capture_output=True,
                text=True,
                timeout=15,
                check=True,
            ).stdout

        try:
            ready(proc, p4, identity)
            password = "Aa1!" + secrets.token_hex(12) + "\n"
            p4("passwd", data=password * 2)
            p4("login", data=password)
            p4(
                "client",
                "-i",
                data=f"Client: fixture\nRoot: {work}\nView:\n\t//depot/... //fixture/...\n",
            )
            (work / "lintpile.toml").write_text(
                '[workspace]\nvcs="perforce"\ncache_dir=".cache"\n'
                f"{workspace_settings}\n[policy]\nfail_on_categories=[]\n",
                encoding="utf-8",
                newline="\n",
            )
            yield work, env, p4
            ready(proc, p4, identity)
            p4("admin", "stop")
            proc.wait(timeout=10)
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait(timeout=10)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("setup", "shell"))
    if parser.parse_args().action == "setup":
        binaries(setup=True)
        print("Verified P4 and P4D in", BIN)
        return 0
    with workspace() as (work, env, _):
        print("Disposable workspace:", work, "on", env["P4PORT"], flush=True)
        print("Use exit to stop the server and discard all changes.", flush=True)
        shell = [os.environ["COMSPEC"], "/d"] if os.name == "nt" else ["/bin/sh"]
        return subprocess.run(shell, cwd=work, env=env).returncode


if __name__ == "__main__":
    raise SystemExit(main())
