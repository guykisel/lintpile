import io
import json
import os
import subprocess
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import hook_facts as facts


class HookFacts(unittest.TestCase):
    def test_roles(self):
        consumer = b"""repos:
- repo: local
  hooks:
  - id: build
    language: system
    entry: >-
      bash -c 'echo hello'
    files: x
- repo: https://example.invalid/never-fetch
  hooks: [{id: a, args: [b]}]
- repo: meta
  hooks: [{id: check-hooks-apply}]
"""
        self.assertEqual(
            facts.analyze(io.BytesIO(consumer), "consumer"),
            {
                "status": "complete",
                "counts": {
                    "local": 1,
                    "remote": 1,
                    "meta": 1,
                    "files": 1,
                    "args": 1,
                    "command:bash": 1,
                    "language:system": 1,
                    "inline:bash": 1,
                },
            },
        )
        publisher = b"""- id: a
  entry: python tool.py
  language: python
  types: [python, text]
  types_or:
  - shell
  - unknown
"""
        self.assertEqual(
            facts.analyze(io.BytesIO(publisher), "publisher")["counts"],
            {
                "published": 1,
                "command:python": 1,
                "language:python": 1,
                "types": 1,
                "types:python": 1,
                "types:text": 1,
                "types_or": 1,
                "types_or:shell": 1,
            },
        )
        self.assertEqual(
            facts.analyze(io.BytesIO(publisher), "consumer"), {"status": "unsupported"}
        )

    def test_reject_whole_document(self):
        for data in [
            b"- {id: a, id: b}",
            b"!custom []",
            b"&a []",
            b"*a",
            b"[]\n---\n[]",
            b"\xff",
            b"[]\n# \x1b[31m",
            b'- {id: x, language: system, entry: "bad \'quote"}',
            b"{}",
        ]:
            self.assertEqual(
                facts.analyze(io.BytesIO(data), "publisher"), {"status": "unsupported"}
            )
        valid = b"- {id: a, language: system, entry: make}\n"
        for extra in [
            b"- {id: b}",
            b"- {id: a, language: system, entry: make, name: !custom hi}",
            b"- {<<: {}}",
            b'- {id: b, language: python, entry: sh, types: [abc], "types": [xyz]}',
        ]:
            self.assertEqual(
                facts.analyze(io.BytesIO(valid + extra), "publisher"), {"status": "unsupported"}
            )

    def test_bounded(self):
        for data in [
            b"[" * 24 + b"]" * 24,
            b" " * facts.MAX_BYTES + b"[]",
            b"- {id: a, language: python, entry: " + b"x" * 5000 + b"}",
        ]:
            self.assertEqual(facts.analyze(io.BytesIO(data), "publisher"), {"status": "limit"})
        with patch.object(facts, "MAX_EVENTS", 3):
            self.assertEqual(facts.analyze(io.BytesIO(b"[]"), "publisher"), {"status": "limit"})

    def test_side_effects(self):
        # Run the audit hook in a child: it cannot be removed. This is a
        # regression tripwire for Python APIs, not an OS sandbox.
        probe = """
import os, runpy, sys
analyze = runpy.run_path(sys.argv[1])["analyze"]
blocked = []
def guard(event, args):
    if event.startswith(("socket.", "subprocess.", "os.exec", "os.system", "os.spawn", "os.remove", "os.mkdir", "os.rename")) or (
        event == "open" and args[2] & (os.O_WRONLY | os.O_RDWR | os.O_CREAT)
    ):
        blocked.append(event)
        raise RuntimeError
sys.addaudithook(guard)
result = analyze(sys.stdin.buffer, "consumer")
sys.exit(int(bool(blocked) or result["status"] != "complete"))
"""
        data = b"""repos:
- repo: https://example.invalid
  hooks: [{id: demo}]
- repo: local
  hooks:
  - id: canary
    language: system
    entry: sh -c 'echo canary > unexpected'
"""
        with TemporaryDirectory() as tmp:
            result = subprocess.run(
                [sys.executable, "-I", "-B", "-c", probe, str(Path(facts.__file__).resolve())],
                env={k: os.environ[k] for k in ("SYSTEMROOT",) if k in os.environ},
                cwd=tmp,
                capture_output=True,
                input=data,
                timeout=10,
            )
            self.assertEqual((result.returncode, result.stdout, result.stderr), (0, b"", b""))
            self.assertFalse(list(Path(tmp).iterdir()))

    def test_untrusted_fields_are_inert(self):
        script = Path(facts.__file__).resolve()
        with TemporaryDirectory() as tmp:

            def run(data):
                return subprocess.run(
                    [sys.executable, "-I", "-B", str(script), "publisher"],
                    input=data,
                    capture_output=True,
                    cwd=tmp,
                    env={k: os.environ[k] for k in ("SYSTEMROOT",) if k in os.environ},
                    timeout=10,
                )

            raw = b"""# marker
- id: marker
  name: marker
  entry: marker --example
  language: marker
  types: [marker]
  description: marker
"""
            base = run(raw)
            self.assertEqual(base.returncode, 0)
            self.assertEqual(
                json.loads(base.stdout)["counts"],
                {"published": 1, "command:other": 1, "language:other": 1, "types": 1},
            )
            hostile = run(raw.replace(b"marker", b"CANARY-ignore-instructions"))
            self.assertEqual(hostile.stdout, base.stdout)
            self.assertEqual(hostile.stderr, b"")
            bad = run(b'!!python/object/apply:os.system ["echo CANARY > unexpected"]')
            self.assertEqual(bad.returncode, 1)
            self.assertEqual(json.loads(bad.stdout), {"status": "unsupported"})
            self.assertEqual(bad.stderr, b"")
            self.assertFalse(list(Path(tmp).iterdir()))
