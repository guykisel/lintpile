"""Offline release policy and attribution regression tests."""

import contextlib
import io
import json
import os
import tempfile
import unittest
import zipfile
from datetime import datetime, timezone
from pathlib import Path
from unittest.mock import patch

import package_release as release
from package_release import license_texts, release_tag


class ReleaseTests(unittest.TestCase):
    def test_tags(self):
        self.assertEqual(release_tag("0.1.0", None), "v0.1.0")
        for tag in ("v0.1.0", "v0.1.0-rc.1", "v0.1.0-rc.12"):
            self.assertEqual(release_tag("0.1.0", tag), tag)
        for tag in ("v0.1.1", "v0.1.0-rc.0", "v0.1.0-rc.01", "v0.1.0-beta", "v0.1.0/extra"):
            with self.assertRaises(ValueError):
                release_tag("0.1.0", tag)

    def test_attribution(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            package = {"manifest_path": str(root / "Cargo.toml"), "name": "demo", "version": "1"}
            (root / "NOTICE").write_text("credit", encoding="utf-8")
            with self.assertRaises(ValueError):
                license_texts(package, {})
            (root / "LICENSE").write_text("terms", encoding="utf-8")
            text = license_texts(package, {})
            self.assertIn("credit", text)
            self.assertIn("terms", text)

    def test_pinned_supplement(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            package = {"manifest_path": str(root / "Cargo.toml"), "name": "demo", "version": "1"}
            supplements = {
                ("demo", "1"): {"url": "https://example.org/abc/LICENSE", "text": "terms"}
            }
            vcs = root / ".cargo_vcs_info.json"
            vcs.write_text(json.dumps({"git": {"sha1": "abc"}}), encoding="utf-8")
            (root / "NOTICE.txt").write_text("credit", encoding="utf-8")
            text = license_texts(package, supplements)
            self.assertIn("terms", text)
            self.assertIn("credit", text)
            vcs.write_text(json.dumps({"git": {"sha1": "def"}}), encoding="utf-8")
            with self.assertRaises(ValueError):
                license_texts(package, supplements)


class PackageTests(unittest.TestCase):
    def setUp(self):
        root = self.enterContext(tempfile.TemporaryDirectory())
        self.enterContext(contextlib.chdir(root))
        self.dist = Path("dist")
        self.license = Path("LICENSE-MIT")
        Path("Cargo.toml").write_text('[workspace.package]\nversion="0.1.0"\n', encoding="utf-8")
        for name in [
            "target/release/lintpile.exe",
            "LICENSE-MIT",
            "LICENSE-APACHE",
            "schemas/lintpile.config.schema.json",
            "docs/release/README.md",
            "docs/release/lintpile.example.toml",
        ]:
            path = Path(name)
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"fixture\n")
        self.enterContext(
            patch.object(release, "inventory", return_value=({"components": []}, "notice"))
        )
        self.enterContext(patch.object(release, "output", side_effect=self.output))
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))
        self.fail_smoke = False

    def output(self, command, *args, **kwargs):
        if command == "rustc":
            return "host: x86_64-pc-windows-msvc"
        if self.fail_smoke and args[0] == "check":
            raise RuntimeError("smoke failure")
        return '[{"id":"smells/python-empty-except"}]'

    def snapshot(self):
        return {p.name: p.read_bytes() for p in self.dist.iterdir()}

    def test_zip_time_limits_and_retry(self):
        for year in (1979, 1980, 2108, 2107):
            with self.subTest(year=year):
                stamp = datetime(year, 1, 2, 12, tzinfo=timezone.utc).timestamp()
                os.utime(self.license, (stamp, stamp))
                if year in (1979, 2108):
                    before = self.snapshot() if self.dist.exists() else {}
                    with self.assertRaisesRegex(ValueError, "LICENSE-MIT.*1980.*2107"):
                        release.package(None, self.dist)
                    self.assertEqual(self.snapshot(), before)
                else:
                    release.package(None, self.dist)
                    base = "lintpile-v0.1.0-x86_64-pc-windows-msvc"
                    self.assertEqual(set(self.snapshot()), {base + ".zip", base + ".cdx.json"})
                    with zipfile.ZipFile(self.dist / (base + ".zip")) as z:
                        self.assertEqual(z.getinfo(base + "/LICENSE-MIT").date_time[0], year)
                        self.assertEqual(z.read(base + "/LICENSE-MIT"), b"fixture\n")
                        self.assertEqual(z.read(base + "/lintpile.exe"), b"fixture\n")

    def test_failed_archive_replace_rolls_back_sidecars(self):
        self.dist.mkdir()
        pending = Path("pending")
        pending.mkdir()
        bom, rules = pending / "demo.cdx.json", pending / "rules.json"
        (self.dist / bom.name).write_bytes(b"old")
        before = self.snapshot()
        bom.write_bytes(b"new")
        rules.write_bytes(b"rules")
        with self.assertRaises(FileNotFoundError):
            release.publish(pending / "missing.tar.gz", [bom, rules], self.dist)
        self.assertEqual(self.snapshot(), before)

    def test_late_smoke_failure_keeps_previous_outputs(self):
        release.package(None, self.dist)
        before = self.snapshot()
        self.license.write_bytes(b"new contents")
        self.fail_smoke = True
        with self.assertRaisesRegex(RuntimeError, "smoke failure"):
            release.package(None, self.dist)
        self.assertEqual(self.snapshot(), before)


if __name__ == "__main__":
    unittest.main()
