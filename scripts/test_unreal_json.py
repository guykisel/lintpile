"""Exercise plan ingestion before the editor boundary, including isolated scripts."""

import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from unreal_json import load


class PlanTests(unittest.TestCase):
    def test_exporters_reject_ambiguous_plans_before_importing_unreal(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            plan = root / "plan.json"
            for adapter, prefix in [
                ("input", "INPUT"),
                ("launch", "LAUNCH"),
                ("redirectors", "REDIRECT"),
                ("collision", "COLLISION"),
                ("cues", "CUE"),
                ("widget", "TICK"),
                ("widget", "WIDGET"),
            ]:
                script = Path(__file__).resolve().with_name(f"export_unreal_{adapter}.py")
                output = root / f"test.unreal-{adapter}.json"
                env = {k: v for k, v in os.environ.items() if not k.startswith("LINTPILE_")}
                env[f"LINTPILE_{prefix}_PLAN"] = str(plan)
                env[f"LINTPILE_{prefix}_OUTPUT"] = str(output)
                for fields in [
                    '"complete":false,"complete":true',
                    '"complete":true,"complete":false',
                    r'"items":[{"id":1,"\u0069d":1}]',
                ]:
                    with self.subTest(prefix=prefix, fields=fields):
                        plan.write_text('{"widgets":[],' + fields + "}", encoding="utf-8")
                        result = subprocess.run(
                            [sys.executable, "-I", "-B", script],
                            cwd=root,
                            env=env,
                            capture_output=True,
                            timeout=15,
                        )
                        self.assertNotEqual(result.returncode, 0)
                        self.assertIn(b"ValueError: duplicate JSON field", result.stderr)
                        self.assertFalse(output.exists())

    def test_repeated_names_in_separate_objects_are_valid(self):
        with tempfile.TemporaryDirectory() as temp:
            plan = Path(temp) / "plan.json"
            plan.write_text(r'{"items":[{"id":1},{"\u0069d":2}]}', encoding="utf-8")
            self.assertEqual(load(plan), {"items": [{"id": 1}, {"id": 2}]})
