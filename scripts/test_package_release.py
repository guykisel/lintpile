"""Offline release policy and attribution regression tests."""

import json
import tempfile
import unittest
from pathlib import Path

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


if __name__ == "__main__":
    unittest.main()
