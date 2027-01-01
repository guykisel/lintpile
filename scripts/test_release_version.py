"""Scheduled release version controls."""

import tempfile
import tomllib
import unittest
from pathlib import Path

from release_version import next_tag, stamp


class VersionTests(unittest.TestCase):
    def test_first_and_following(self):
        self.assertEqual(next_tag("v0.2.0", "v0.1.18"), "v0.2.0")
        self.assertEqual(next_tag("v0.2.0", "v0.2.9"), "v0.2.10")
        self.assertEqual(next_tag("v0.2.4", "v0.2.3"), "v0.2.4")
        for latest in ("v0.3.0", "v0.2.01", "v0.2.0-rc.1", "v0.2.0\ntag=bad"):
            with self.subTest(latest=latest), self.assertRaises(ValueError):
                next_tag("v0.2.0", latest)

    def test_only_local_versions_change(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest = root / "Cargo.toml"
            lock = root / "Cargo.lock"
            manifest.write_text('[workspace.package]\nversion = "0.2.0"\n', encoding="utf-8")
            local = '[[package]]\nname = "local"\nversion = "0.2.0"\n'
            external = '[[package]]\nname = "other"\nversion = "0.2.0"\nsource = "registry"\n'
            lock.write_text(local + external, encoding="utf-8")
            for tag in ("v0.1.9", "v0.3.0", "v0.2.1-beta"):
                with self.assertRaises(ValueError):
                    stamp(root, tag)
            stamp(root, "v0.2.1")
            stamp(root, "v0.2.1")
            self.assertEqual(
                tomllib.loads(manifest.read_text())["workspace"]["package"]["version"], "0.2.1"
            )
            self.assertEqual(lock.read_text(), local.replace("0.2.0", "0.2.1") + external)
            with self.assertRaises(ValueError):
                stamp(root, "v0.2.0")
            lock.write_text(local, encoding="utf-8")
            with self.assertRaises(ValueError):
                stamp(root, "v0.2.2")
            self.assertEqual(lock.read_text(), local)
