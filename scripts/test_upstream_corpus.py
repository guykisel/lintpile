import hashlib
import io
import json
import subprocess
import sys
import tarfile
import time
import unittest
from argparse import Namespace
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import upstream_corpus as upstream


def package(name, *edges, version="1", source=upstream.REGISTRY):
    entry = dict(name=name, version=version, dependencies=list(edges))
    if source:
        entry["source"] = source
    return entry


def archive(*paths):
    stream = io.BytesIO()
    with tarfile.open(fileobj=stream, mode="w:gz") as tar:
        for path in paths:
            member = tarfile.TarInfo(path)
            member.size = 3
            tar.addfile(member, io.BytesIO(b"abc"))
    return stream.getvalue()


class UpstreamTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.budget = upstream.Budget(time.monotonic() + 30)

    def test_graph(self):
        packages = [
            package("root", "a", "b", source=None),
            package("a", "shared 1", "shared 2"),
            package("b", "shared 1"),
            package("shared", "a"),
            package("shared", version="2"),
            package("unreachable"),
        ]
        direct = [(1, 1, [0]), (2, 1, [0])]
        self.assertEqual(upstream.plan(packages, 1), direct)
        self.assertEqual(upstream.plan(packages, 2), direct + [(3, 2, [1, 2]), (4, 2, [1])])
        self.assertEqual(upstream.plan(packages, 10)[0], (1, 1, [0, 3]))
        packages[1]["dependencies"] = ["shared"]
        with self.assertRaises(ValueError):
            upstream.plan(packages, 2)

    def test_qualified(self):
        packages = [
            package("a", f"x 1 ({upstream.REGISTRY})", source=None),
            package("x", source="git+untrusted"),
            package("x"),
        ]
        self.assertEqual(upstream.plan(packages, 1), [(2, 1, [0])])

    def test_limits(self):
        data = archive("x/lib.rs")
        for budget in (
            upstream.Budget(0),
            upstream.Budget(self.budget.deadline, files=0),
            upstream.Budget(self.budget.deadline, remaining=1),
        ):
            with self.assertRaises(TimeoutError):
                upstream.stage(data, "x", self.root, budget)
        self.assertEqual(list(self.root.iterdir()), [])

    def test_invalid_paths(self):
        for path in ("x/../outside.rs", "x/C:bad.rs", "y/lib.rs", "x/aux.rs", "x/a\\b.rs"):
            with self.assertRaises(ValueError):
                upstream.stage(archive(path), "x", self.root, self.budget)
        self.assertEqual(list(self.root.iterdir()), [])

    def test_isolation(self):
        data = archive("x/src/lib.rs", "x/lintpile.toml", "x/Cargo.lock", "x/rules.yaml")

        def check(cmd, *, cwd, env, **kwargs):
            self.assertNotIn("LINTPILE_RULE_DIRS", env)
            self.assertEqual(cmd[cmd.index("--config") + 1], cwd / "lintpile.toml")
            self.assertEqual((cwd / "lintpile.toml").read_bytes(), b"")
            self.assertEqual(set(cwd.iterdir()), {cwd / "lintpile.toml", cwd / "src"})
            self.assertEqual((cwd / "src/lib.rs").read_bytes(), b"abc")
            metrics = dict(
                files_scanned=2, source_coverage=dict(binary=0, over_limit=0, invalid_utf8=0)
            )
            cmd[-1].write_text(json.dumps(dict(metrics=metrics, diagnostics=[])), encoding="utf-8")

        with (
            patch.dict("os.environ", {"LINTPILE_RULE_DIRS": "untrusted"}),
            patch.object(subprocess, "run", check),
        ):
            self.assertEqual(upstream.scan("exe", data, "x", self.budget)["status"], "scanned")
            self.assertEqual(
                upstream.scan("exe", archive("x/README"), "x", self.budget)["status"], "empty"
            )

    def test_wide_and_missing(self):
        args = Namespace(
            lock=self.root / "Cargo.lock",
            cache=self.root,
            exe=Path(sys.executable),
            depth=1,
            limit=3,
            seconds=20,
            ripgrep=None,
            reports=None,
        )
        data = archive("x-1/lib.rs")
        sha = hashlib.sha256(data).hexdigest()
        (self.root / "x-1.crate").write_bytes(data)
        (self.root / "y-1.crate").write_bytes(b"stale")
        names = ["x", "y", "z"] + [f"x{i}" for i in range(100)]
        lock = (
            f'version=4\n[[package]]\nname="app"\nversion="1"\ndependencies={json.dumps(names)}\n'
        )
        for name in names:
            lock += f'[[package]]\nname="{name}"\nversion="1"\nsource="{upstream.REGISTRY}"\nchecksum="{sha}"\n'
        args.lock.write_text(lock, encoding="utf-8")
        with patch.object(upstream, "scan", return_value={"status": "scanned"}) as scan:
            result = upstream.run(args)
        scan.assert_called_once()
        self.assertEqual(result["omitted"], 100)
        self.assertEqual(
            [r["status"] for r in result["targets"]], ["scanned", "checksum", "missing"]
        )
