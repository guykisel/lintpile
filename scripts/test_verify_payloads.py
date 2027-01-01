"""Exercise the Rust comparison through both immutable release inputs."""

import contextlib
import hashlib
import io
import itertools
import json
import os
import struct
import subprocess
import tempfile
import unittest
import zipfile
import zlib
from pathlib import Path
from unittest.mock import patch

import verify_release_inventory as gate

ROOT = Path(__file__).resolve().parents[1]
SCOPE = 'target = "base"\nrevision = "approved"\n'


def png(red, level=0):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(bytes([0, red, 12, 200]), level))
        + chunk(b"IEND", b"")
    )


DRY, WET, SNOW = (png(red) for red in (16, 92, 215))
DIGEST = "107431c2724ff9f3d4ac61e6574f03c7891c7ea7f8e94b5f3b2fe3da581b824d"
POINTER = f"version https://git-lfs.github.com/spec/v1\noid sha256:{DIGEST}\nsize 72\n"


def reference(name, data):
    return (
        f'[[files]]\npath="{name}"\nsize={len(data)}\nsha256="{hashlib.sha256(data).hexdigest()}"\n'
    )


class PayloadTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        subprocess.run(
            [
                "cargo",
                "build",
                "--frozen",
                "-q",
                "-p",
                "lintpile-formats",
                "--example",
                "verify_payloads",
            ],
            cwd=ROOT,
            check=True,
            timeout=300,
        )
        target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
        cls.verifier = (
            target
            / "debug/examples"
            / ("verify_payloads.exe" if os.name == "nt" else "verify_payloads")
        )

    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.policy = root / "policy.toml"
        self.record = root / "producer.toml"
        self.archive = root / "edition.zip"
        self.policy.write_text(
            'target="base"\nrequired=["dry.png"]\noptional=["wet.png"]', encoding="utf-8"
        )
        self.write(SCOPE + reference("dry.png", DRY))

    def write(self, text):
        self.record.write_text(text, encoding="utf-8")

    def pack(self, entries, compression=zipfile.ZIP_STORED):
        with zipfile.ZipFile(self.archive, "w") as archive:
            for name, data in entries:
                archive.writestr(zipfile.ZipInfo(name, (2020, 1, 1, 0, 0, 0)), data, compression)
        return hashlib.sha256(self.archive.read_bytes()).hexdigest()

    def check(self, digest, expected, *, contents=True):
        output = io.StringIO()
        args = [str(self.policy), str(self.archive), "--target", "base", "--sha256", digest]
        if contents:
            args.extend(
                [
                    "--payloads",
                    str(self.record),
                    "--revision",
                    "approved",
                    "--verifier",
                    str(self.verifier),
                ]
            )
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(output):
            self.assertEqual(gate.main(args), expected, output.getvalue())
        for private in [DIGEST, "Game", ".png", str(self.record)]:
            self.assertNotIn(private, output.getvalue())
        return output.getvalue()

    def test_zip_permutations_preserve_membership_not_bindings(self):
        names = ["Game/dry.png", "Game/wet.png", "Game/snow.png"]
        originals = [DRY, WET, SNOW]
        self.policy.write_text(
            f'target="base"\nrequired={json.dumps(names)}\noptional=[]', encoding="utf-8"
        )
        self.write(SCOPE + "".join(reference(n, d) for n, d in zip(names, originals)))
        for order in itertools.permutations(range(3)):
            wrong = sum(i != j for i, j in enumerate(order))
            entries = [(name, originals[j]) for name, j in zip(names, order)]
            for sequence in (entries, reversed(entries)):
                digest = self.pack(sequence)
                self.check(digest, 0, contents=False)
                report = self.check(digest, int(wrong != 0))
                self.assertIn(f"WrongDigest={wrong}" if wrong else "Verified=3", report)

    def test_policy_and_archive_guards_still_apply(self):
        valid = self.pack([("dry.png", DRY)], zipfile.ZIP_DEFLATED)
        self.assertIn("OmittedOptional=1", self.check(valid, 0))
        self.check("0" * 64, 2)
        self.assertIn(
            "UnknownReference=1", self.check(self.pack([("dry.png", DRY), ("wet.png", WET)]), 2)
        )
        moved = self.check(self.pack([("secret.png", DRY)]), 1)
        self.assertIn("MissingRequired=1", moved)
        self.assertIn("Unexpected=1", moved)
        with self.assertWarns(UserWarning):
            duplicate = self.pack([("dry.png", DRY)] * 2)
        self.check(duplicate, 2)
        self.pack([("dry.png", DRY)])
        self.archive.write_bytes(self.archive.read_bytes().replace(DRY, WET))
        self.check(hashlib.sha256(self.archive.read_bytes()).hexdigest(), 2)

    def test_invalid_approval_is_not_an_unknown_or_a_match(self):
        digest = self.pack([("dry.png", DRY)])
        row = reference("dry.png", DRY)
        for text in [
            SCOPE.replace("approved", "old") + row,
            SCOPE.replace("base", "other") + row,
            SCOPE + row * 2,
            SCOPE + row.replace(DIGEST, "x"),
            SCOPE + row + 'pointer="invalid"',
            SCOPE + row.replace("dry.png", "unknown.png"),
            SCOPE + '[[files]]\npath="dry.png"\npointer="bad"',
        ]:
            self.write(text)
            self.assertIn("unverified", self.check(digest, 2))
        self.write(SCOPE + "files=[]")
        self.assertIn("UnknownReference=1", self.check(digest, 2))

    def test_check_both_length_and_digest_across_read_boundaries(self):
        digest = self.pack([("dry.png", DRY)])
        for size in (71, 73):
            wrong = POINTER.replace("size 72", f"size {size}")
            self.write(SCOPE + f'[[files]]\npath="dry.png"\npointer={json.dumps(wrong)}')
            self.assertIn("WrongSize=1", self.check(digest, 1))
        block = bytes(65536)
        self.write(SCOPE + reference("dry.png", block + b"a"))
        self.check(self.pack([("dry.png", block + b"a")]), 0)
        self.assertIn("WrongDigest=1", self.check(self.pack([("dry.png", block + b"b")]), 1))

    def test_consumer_checks_each_delivery_not_the_store(self):
        self.assertEqual(hashlib.sha256(DRY).hexdigest(), DIGEST)
        self.write(SCOPE + f'[[files]]\npath="dry.png"\npointer={json.dumps(POINTER)}')
        for content, expected, reason in [
            (DRY, 0, "Verified"),
            (WET, 1, "WrongDigest"),
            (bytes(72), 1, "WrongDigest"),
            (DRY[:-9] + bytes(9), 1, "WrongDigest"),
            (png(16, 9), 1, "WrongSize"),
            (POINTER.encode(), 1, "WrongSize"),
            (DRY[:-1], 1, "WrongSize"),
            (DRY + b"!", 1, "WrongSize"),
            (None, 2, "Unavailable"),
        ]:
            snapshot = {"dry.png": content}
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                status, verified = gate.check_snapshot(
                    snapshot, self.policy, self.record, "base", "approved", self.verifier
                )
            snapshot["dry.png"] = WET
            self.assertEqual(status, expected)
            self.assertEqual(verified, {"dry.png": DRY} if expected == 0 else None)
            self.assertIn(f"{reason}=1", output.getvalue())
        with patch.object(gate, "MAX_BYTES", 71), contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertEqual(
                gate.check_snapshot(
                    {"dry.png": DRY}, self.policy, self.record, "base", "approved", self.verifier
                ),
                (2, None),
            )
            self.assertIn("BudgetExceeded=1", out.getvalue())
