"""Compare project-owned facts and an explicitly invoked adapter on the stock CLI."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SAMPLE = ROOT / "examples/dialogue"
GATE = "dialogue/copied-guard"
KEY = "state-keys/possible-typo"
PORTABLE = "dialogue/condition-key"


class DialogueTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        subprocess.run(
            ["cargo", "build", "--frozen", "-q", "-p", "lintpile-cli"],
            cwd=ROOT,
            check=True,
            timeout=300,
        )
        target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
        cls.cli = target / "debug" / ("lintpile.exe" if os.name == "nt" else "lintpile")

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.sample = self.root / "sample"
        shutil.copytree(SAMPLE, self.sample, ignore=shutil.ignore_patterns(".cache"))

    def export(self, dialect: str, error: str = "") -> Path:
        output = self.root / "facts"
        result = subprocess.run(
            [
                sys.executable,
                "-I",
                "-B",
                self.sample / "export.py",
                dialect,
                self.sample / "fixtures" / dialect,
                output,
            ],
            capture_output=True,
            encoding="utf-8",
            timeout=20,
        )
        self.assertEqual(result.returncode, 2 if error else 0, result.stderr)
        if error:
            self.assertIn(error, result.stderr)
            self.assertFalse(output.exists())
        return output

    def check(self, root: Path, *paths: str, config="lintpile.toml", hits=0, error="", fresh=False):
        paths = paths or ("dialogue.py", "quest.py")
        result = subprocess.run(
            [
                self.cli,
                "--config",
                config,
                "check",
                "--shadow",
                "--format",
                "json",
                *(["--no-cache"] if fresh else []),
                *paths,
            ],
            cwd=root,
            capture_output=True,
            encoding="utf-8",
            timeout=30,
        )
        self.assertEqual(result.returncode, 2 if error else 0, result.stderr)
        if error:
            self.assertIn(error, result.stderr)
            return []
        report = json.loads(result.stdout)
        self.assertEqual(report["metrics"]["cache_hits"], hits)
        self.assertEqual(
            report["metrics"]["files_scanned"],
            len(paths),
        )
        self.assertFalse(any(d.get("fix") for d in report["diagnostics"]))
        return report["diagnostics"]

    def test_current(self):
        root = self.export("text")
        for name in ["dialogue.py", "quest.py"]:
            self.assertEqual((root / name).read_bytes(), (self.sample / name).read_bytes())
        cold = self.check(root)
        self.assertEqual(self.check(self.sample), cold)
        self.assertEqual(self.check(root, hits=2), cold)
        self.assertEqual([d["rule_id"] for d in cold], [KEY, GATE])
        key, gate = cold
        self.assertEqual([d["linter"] for d in cold], ["state-keys", "yaml"])
        self.assertEqual([d["location"]["path"] for d in cold], ["dialogue.py", "dialogue.py"])
        self.assertEqual(key["location"]["span"], {"start": 11, "end": 33})
        self.assertEqual(gate["location"]["span"], {"start": 36, "end": 124})
        writer = key["related"][0]["location"]
        self.assertEqual(writer["path"], "quest.py")
        self.assertEqual(writer["span"], {"start": 12, "end": 33})
        self.assertEqual(self.check(root, "quest.py", hits=1), [key])

        # A new source provides the exact key. Removing it must restore the finding.
        settings = root / "lintpile.toml"
        original = settings.read_text(encoding="utf-8")
        (root / "extra.py").write_bytes(b'write_flag("port: harbour repaired")\n')
        settings.write_text(
            original.replace('"quest.py"', '"quest.py", "extra.py"'), encoding="utf-8"
        )
        self.assertEqual(self.check(root), [gate])
        settings.write_text(original, encoding="utf-8")
        self.assertEqual(self.check(root), cold)
        settings.write_text(
            original.replace("external_keys = []", 'external_keys = ["port: harbour repaired"]'),
            encoding="utf-8",
        )
        self.assertEqual(self.check(root), [gate])
        settings.write_text(original, encoding="utf-8")
        self.assertEqual(self.check(root), cold)
        (root / "quest.py").write_bytes(b'write_flag("port: harbour repaired")\n')
        self.assertEqual(self.check(root, hits=1), [gate])
        self.assertEqual(self.check(root, fresh=True), [gate])
        shutil.rmtree(root / "gates")
        self.check(root, error="missing required YAML rule directory")

    def test_portable(self):
        root = self.export("text")
        config = "portable.toml"
        cold = self.check(root, config=config)
        self.assertEqual([d["rule_id"] for d in cold], [GATE, PORTABLE])
        self.assertEqual(cold[1]["location"]["span"], {"start": 214, "end": 285})
        self.assertEqual(self.check(root, config=config, hits=2), cold)
        rules = root / "gates/choice.yaml"
        rules.write_bytes(rules.read_bytes().replace(b"pair(", b"other("))
        self.assertEqual(self.check(root, config=config), cold[1:])
        self.assertEqual(self.check(root, fresh=True, config=config), cold[1:])
        rules.unlink()
        missing = subprocess.run(
            [self.cli, "--config", config, "explain", GATE, "--format", "json"],
            cwd=root,
            capture_output=True,
            encoding="utf-8",
            timeout=30,
        )
        self.assertEqual(missing.returncode, 2)
        self.assertIn(GATE, missing.stderr)
        shutil.rmtree(root)

        # Shared prerequisite, not two independent follow-ups. External read has no local writer.
        story = self.sample / "fixtures/text/story.txt"
        story.write_bytes(story.read_bytes().replace(b"has compass", b"has map"))
        shared = self.check(self.export("text"), config=config)
        self.assertEqual([d["rule_id"] for d in shared], [PORTABLE])
        self.assertEqual(shared[0]["location"]["span"], {"start": 206, "end": 277})
        shutil.rmtree(root)
        policy = self.sample / "lintpile.toml"
        policy.write_bytes(
            policy.read_bytes().replace(
                b"external_keys = []", b'external_keys = ["port: harbour repaired"]'
            )
        )
        self.assertEqual(self.check(self.export("text"), config=config), [])

    def test_other_format_and_opt_out(self):
        root = self.export("data")
        (root / "tool.py").write_bytes(b"breakpoint()\n")
        paths = ("dialogue.py", "quest.py", "tool.py")
        current = self.check(root, *paths)
        self.assertEqual([d["rule_id"] for d in current], [KEY, GATE, "smells/python-breakpoint"])
        portable = self.check(root, *paths, config="portable.toml")
        self.assertEqual(
            [d["rule_id"] for d in portable], [GATE, PORTABLE, "smells/python-breakpoint"]
        )
        self.assertEqual(portable[0], current[1])
        (root / "lintpile.toml").write_bytes(b'[workspace]\nvcs = "none"\ncache_dir = ".cache"\n')
        self.assertEqual(self.check(root, *paths), current[-1:])

    def test_fixtures(self):
        subprocess.run(
            [self.cli, "--config", "portable.toml", "test-rules", "tests"],
            cwd=self.sample,
            check=True,
            timeout=30,
        )

    def test_incomplete(self):
        source = self.sample / "fixtures/text/quest.txt"
        # Discovery must not execute the adjacent project adapter.
        adapter = self.sample / "export.py"
        original = adapter.read_bytes()
        adapter.write_bytes(b'open("unexpected", "w").close()\n')
        self.assertEqual(len(self.check(self.sample, config="portable.toml")), 2)
        self.assertFalse((self.sample / "unexpected").exists())
        adapter.write_bytes(original)
        source.write_bytes(b"unsupported\n")
        self.export("text", "unsupported dialogue structure")
        source.unlink()
        self.export("text", "quest.txt")
