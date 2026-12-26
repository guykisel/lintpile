"""End-to-end checks of target policy, final ZIP and non-disclosing output."""

import contextlib
import hashlib
import io
import stat
import tempfile
import unittest
import zipfile
from pathlib import Path

from verify_release_inventory import main

BASE = 'target = "base"\nrequired = ["Game/base.txt"]\noptional = []\n'


class InventoryTests(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.policy = root / "policy.toml"
        self.policy.write_text(BASE, encoding="utf-8")
        self.archive = root / "build.zip"

    def pack(self, *names):
        with zipfile.ZipFile(self.archive, "w", zipfile.ZIP_DEFLATED) as z:
            for name in names:
                z.writestr(name, b"" if str(name).endswith("/") else b"asset")
        return self.digest()

    def digest(self):
        return hashlib.sha256(self.archive.read_bytes()).hexdigest()

    def check(self, expected, digest, target="base"):
        output = io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            code = main(
                [str(self.policy), str(self.archive), "--target", target, "--sha256", digest]
            )
        self.assertEqual(code, expected)
        self.assertNotIn("Game", output.getvalue())
        self.assertNotIn("secret", output.getvalue())
        return output.getvalue()

    def test_edition_and_stale_staging(self):
        simple = self.pack("Game/", "Game/base.txt")
        self.check(0, simple)
        bonus = self.pack("Game/base.txt", "Game/bonus.txt")
        self.check(2, simple)
        self.check(1, bonus)
        self.policy.write_text(
            BASE.replace('"base"', '"plus"').replace("[]", '["Game/bonus.txt"]'), encoding="utf-8"
        )
        self.check(2, bonus)
        self.check(0, bonus, "plus")
        self.check(0, self.pack("Game/base.txt"), "plus")
        self.check(1, self.pack("Game/base.txt", "Game/secret.txt"), "plus")
        self.assertIn("missing=1 unapproved=1", self.check(1, self.pack("Game/secret.txt"), "plus"))
        self.check(1, self.pack("Game/bonus.txt"), "plus")

    def test_unknown_is_not_approval(self):
        link = zipfile.ZipInfo("Game/base.txt")
        link.external_attr = stat.S_IFLNK << 16
        self.check(2, self.pack(link))
        with self.assertWarns(UserWarning):
            duplicate = self.pack("Game/base.txt", "Game/base.txt")
        self.check(2, duplicate)
        for name in (
            "game/Base.txt",
            "Game/../secret.txt",
            "Game/secret.pak",
            "Game/secret/",
            "Game/base.txt/sub.txt",
            "NUL.txt",
            "Game/secret\n.txt",
        ):
            with self.subTest(name=name):
                self.check(2, self.pack("Game/base.txt", name))
        self.archive.write_bytes(b"secret")
        self.check(2, self.digest())
        self.archive.unlink()
        self.check(2, "0" * 64)

    def test_corrupt_member_even_with_matching_archive_digest(self):
        with zipfile.ZipFile(self.archive, "w") as z:
            z.writestr("Game/base.txt", b"asset")
        self.archive.write_bytes(self.archive.read_bytes().replace(b"asset", b"other"))
        self.check(2, self.digest())

    def test_policy_must_be_explicit(self):
        digest = self.pack("Game/base.txt")
        for text in (
            BASE + "typo = 1",
            BASE.replace("[]", '["Game/base.txt"]'),
            BASE.replace("[]", "false"),
            BASE.replace("[]", '["secret.pak"]'),
            '"',
            "",
        ):
            self.policy.write_text(text, encoding="utf-8")
            self.check(2, digest)
