import hashlib
import json
import subprocess
import sys
import unittest
from argparse import Namespace
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import fetch_upstream as fetch


class FetchTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.cache = self.root / "cache"
        self.lock = self.root / "Cargo.lock"
        self.payload = b"locked bytes"
        sha = hashlib.sha256(self.payload).hexdigest()
        self.lock.write_text(
            f'''version=4
[[package]]
name="app"
version="1"
dependencies=["x 1.0.0", "x 2.0.0", "private"]
[[package]]
name="x"
version="1.0.0"
source="{fetch.REGISTRY}"
checksum="{sha}"
[[package]]
name="x"
version="2.0.0"
source="{fetch.REGISTRY}"
checksum="{sha}"
[[package]]
name="private"
version="1"
source="git+https://example.invalid/ignored"
checksum="{sha}"
''',
            encoding="utf-8",
        )
        self.args = Namespace(
            lock=self.lock,
            cache=self.cache,
            limit=3,
            depth=1,
            seconds=30,
            max_mib=1,
            download_public=None,
        )
        factory = patch("fetch_upstream.http.client.HTTPSConnection")
        self.http = factory.start()
        self.addCleanup(factory.stop)
        self.conn = self.http.return_value
        self.response = self.conn.getresponse.return_value.__enter__.return_value
        self.response.status = 200
        self.response.length = len(self.payload)
        self.response.read1.return_value = self.payload

    def statuses(self):
        return [row["status"] for row in fetch.run(self.args)["targets"]]

    def test_offline_preview_confirmation_and_reuse(self):
        self.assertEqual(self.statuses(), ["missing", "missing", "unsupported"])
        self.assertFalse(self.cache.exists())
        self.args.download_public = "stale"
        with self.assertRaises(ValueError):
            fetch.run(self.args)
        self.http.assert_not_called()
        self.args.download_public = hashlib.sha256(self.lock.read_bytes()).hexdigest()
        self.assertEqual(self.statuses(), ["downloaded", "downloaded", "unsupported"])
        self.assertEqual(
            [call.args for call in self.http.call_args_list], [("static.crates.io",)] * 2
        )
        self.assertEqual(
            [call.args for call in self.conn.request.call_args_list],
            [("GET", f"/crates/x/x-{v}.0.0.crate") for v in (1, 2)],
        )
        self.http.reset_mock()
        self.assertEqual(self.statuses(), ["verified", "verified", "unsupported"])
        path = self.cache / "x-1.0.0.crate"
        self.assertEqual(path.read_bytes(), self.payload)
        path.write_bytes(b"local edit")
        self.assertEqual(self.statuses(), ["conflict", "verified", "unsupported"])
        self.assertEqual(path.read_bytes(), b"local edit")
        self.http.assert_not_called()

    def test_refuse_without_publishing(self):
        self.args.limit = 1
        self.args.download_public = fetch.run(self.args)["lock"]
        for case, (status, size, chunks, expected) in enumerate(
            [
                (302, 12, [], "failed"),
                (200, None, [], "failed"),
                (200, 12, [b"x", b""], "failed"),
                (200, 12, [b"! " * 6], "checksum"),
                (200, fetch.MIB + 1, [], "budget"),
                (200, 12, [TimeoutError()], "budget"),
            ]
        ):
            with self.subTest(status=status, size=size, expected=expected):
                self.args.cache = self.cache / str(case)
                self.response.status = status
                self.response.length = size
                self.response.read1.side_effect = chunks
                self.assertEqual(self.statuses(), [expected])
                self.assertFalse(self.args.cache.exists())

    def test_interrupted_body_reserves_its_declared_size(self):
        self.args.download_public = fetch.run(self.args)["lock"]
        self.response.length = fetch.MIB
        self.response.read1.side_effect = [b"partial", b"", b""]
        self.assertEqual(self.statuses(), ["failed", "budget"])
        self.assertEqual(self.response.read1.call_count, 2)
        self.assertFalse(self.cache.exists())

    def test_publication_race(self):
        self.args.download_public = fetch.run(self.args)["lock"]
        self.args.limit = 1

        def racing_writer(*args):
            self.cache.mkdir()
            (self.cache / "x-1.0.0.crate").write_bytes(b"other writer")
            return self.payload

        with patch.object(fetch, "download", racing_writer):
            self.assertEqual(self.statuses(), ["failed"])
        self.assertEqual((self.cache / "x-1.0.0.crate").read_bytes(), b"other writer")
        self.assertEqual(len(list(self.cache.iterdir())), 1)

    def test_cli_preview_from_outside_the_repo(self):
        cmd = [
            sys.executable,
            "-B",
            fetch.__file__,
            "--lock",
            self.lock,
            "--cache",
            self.cache,
            "--limit",
            "1",
        ]
        preview = subprocess.run(cmd, cwd=self.root, capture_output=True, timeout=10)
        self.assertEqual(preview.returncode, 1)
        plan = json.loads(preview.stdout)
        self.assertEqual(plan["omitted"], 2)
        self.assertNotIn(b"private", preview.stdout)
        self.lock.write_bytes(self.lock.read_bytes() + b"\n")
        refused = subprocess.run(
            [*cmd, "--download-public", plan["lock"]],
            cwd=self.root,
            capture_output=True,
            timeout=10,
        )
        self.assertEqual(refused.returncode, 2)
        self.assertFalse(self.cache.exists())
