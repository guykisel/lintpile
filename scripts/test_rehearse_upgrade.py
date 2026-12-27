import hashlib
import tempfile
import unittest
from pathlib import Path

from rehearse_upgrade import POLICY, UPGRADE, install, restore_policy


class UpgradeTests(unittest.TestCase):
    def test_installed_bytes_must_match_the_reviewed_artifact(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp, "candidate")
            target = Path(tmp, "installed")
            digest = hashlib.sha256(b"reviewed").hexdigest()
            source.write_bytes(b"reviewed")
            install(source, digest, target)
            self.assertEqual(target.read_bytes(), b"reviewed")
            source.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "digest"):
                install(source, digest, target)

    def test_rollback_refuses_to_overwrite_a_later_policy_edit(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp, "lintpile.toml")
            edited = UPGRADE + b"# subsequent change\n"
            path.write_bytes(edited)
            with self.assertRaisesRegex(ValueError, "reconcile edits"):
                restore_policy(path)
            self.assertEqual(path.read_bytes(), edited)
            path.write_bytes(UPGRADE)
            restore_policy(path)
            self.assertEqual(path.read_bytes(), POLICY)
