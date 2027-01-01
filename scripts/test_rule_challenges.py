"""Challenge the evidence accepted by the rule quality task. Real CLI runs live in that task."""

import json
import sys
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path
from subprocess import CompletedProcess
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "experiments"))
from fixture_report import read_suite
from rule_challenges import Challenge, challenge_rules, check_suite, weaken

CASE = Challenge(
    rule="demo/same",
    fixture="demo/tests/a.py",
    pattern="f($X, $X)",
    weakened="f($X, $Y)",
    positive="f(a,a)",
    contrast="f(a,b)",
    witness="f(a,b)",
)


def suite_result(args, *failures):
    report = {
        "schema": "lintpile.rule-tests.v1",
        "assertions_checked": 2,
        "failures": failures,
    }
    return CompletedProcess(args, int(bool(failures)), json.dumps(report), "")


class RuleChallenges(unittest.TestCase):
    def test_report_needs_consistent_status_and_known_schema(self):
        run = suite_result([])
        run.returncode = 1
        with self.assertRaisesRegex(ValueError, "Unexpected test-rules"):
            read_suite(run)
        run.returncode = 0
        run.stdout = run.stdout.replace("rule-tests.v1", "rule-tests.v2")
        with self.assertRaisesRegex(ValueError, "Unexpected test-rules"):
            read_suite(run)

    def test_only_one_complete_pattern_changes(self):
        line = b"    - pattern: f($X, $X)\r\n"
        other = b"    - pattern: f($X, $X).other()\r\n"
        for source in (other, line + line):
            with self.assertRaisesRegex(ValueError, "one exact pattern"):
                weaken(source, CASE)
        with self.assertRaisesRegex(ValueError, "single-line"):
            weaken(line, replace(CASE, weakened="f($X, $Y)\npattern: g()"))
        self.assertEqual(weaken(line + other, CASE), b"    - pattern: f($X, $Y)\r\n" + other)

    def test_same_rule_same_count_wrong_line_is_not_protection(self):
        def check(suite_line, audit_line):
            def invoke(root, command, *args):
                mismatch = {"kind": "unexpected-hit", "rule_id": CASE.rule}
                if command == "test-rules":
                    return suite_result(
                        args,
                        {
                            "fixture": "demo\\tests\\a.py",
                            "line": suite_line,
                            "mismatch": mismatch,
                        },
                    )
                error = {
                    "code": "rule-audit/fixture",
                    "severity": "error",
                    "fixture": "demo/tests/a.py",
                    "line": audit_line,
                    "mismatch": mismatch,
                }
                return CompletedProcess(args, 1, json.dumps({"findings": [error]}), "")

            return check_suite(root, invoke, CASE)

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fixture = root / "rules" / CASE.fixture
            fixture.parent.mkdir(parents=True)
            fixture.write_text(
                "# ok: demo/same\nf(a,b)\n# ok: demo/same\nf(a,c)\n", encoding="utf-8"
            )
            self.assertEqual(check(2, 2), "demo/tests/a.py:2")
            for suite, audit in [(4, 2), (2, 4), (4, 4)]:
                with self.assertRaisesRegex(ValueError, "expected both"):
                    check(suite, audit)

    def test_no_credit_without_activation_and_a_changed_contrast(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            definition = root / "rules/demo/a.yaml"
            definition.parent.mkdir(parents=True)
            original = b"pattern: f($X, $X)\r\n"
            definition.write_bytes(original)

            def invoke(root, command, *args):
                if command == "test-rules":
                    return suite_result(args)
                if command == "lint-rules":
                    return CompletedProcess(args, 0, '{"findings":[]}', "")
                mutated = definition.read_bytes() != original
                if mutated and scenario == "invalid":
                    raise RuntimeError("loader error")
                positive = (root / args[-1]).read_text(encoding="utf-8").strip() == CASE.positive
                file = "other.py" if scenario == "decoy" else "control.py"
                hit = {"rule_id": CASE.rule, "line": 1, "file": file}
                # Keep the contrast effective even when the positive control is lost.
                if positive:
                    fires = scenario != ("lost positive" if mutated else "inactive")
                else:
                    fires = mutated and scenario != "unchanged"
                status = "violations" if fires else "clean"
                if not positive and scenario == (
                    "partial mutant" if mutated else "partial baseline"
                ):
                    status = "incomplete"
                if scenario == "unknown":
                    status = "unknown"
                result = {
                    "schema_version": "lintpile.agent.v2",
                    "summary": {
                        "files_scanned": 0 if scenario == "skipped" else 1,
                        "status": status,
                    },
                    "findings": [hit] if fires else [],
                }
                return CompletedProcess(args, int(scenario == "failed"), json.dumps(result), "")

            with patch("rule_challenges.CASES", (CASE,)):
                for scenario in (
                    "decoy",
                    "inactive",
                    "lost positive",
                    "unchanged",
                    "invalid",
                    "skipped",
                    "failed",
                    "partial baseline",
                    "partial mutant",
                    "unknown",
                ):
                    with (
                        self.subTest(scenario=scenario),
                        self.assertRaisesRegex(ValueError, "inconclusive"),
                    ):
                        challenge_rules(root, invoke)
                    self.assertEqual(definition.read_bytes(), original)
                scenario = "survivor"
                with self.assertRaisesRegex(AssertionError, r"unprotected.*\nf\(a,b\)"):
                    challenge_rules(root, invoke)
                self.assertEqual(definition.read_bytes(), original)
