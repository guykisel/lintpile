"""Controls for the offline CI step replay. No network, workflow or project code runs."""

import json
import runpy
import unittest
from pathlib import Path

pilot = runpy.run_path(
    str(Path(__file__).resolve().parents[1] / "experiments/validation_coverage.py")
)
HEAD = "a" * 40
FIXTURE = "crates/lintpile-cli/rules/project/tests/version-threshold.rs"
SOURCE = "crates/lintpile-arch/src/lib.rs"


def job(identifier, target):
    def step(name, conclusion):
        return dict(name=name, status="completed", conclusion=conclusion)

    return dict(
        id=identifier,
        name=f"check-and-test ({target}-latest)",
        workflow_name="CI",
        head_sha=HEAD,
        run_id=10,
        run_attempt=2,
        status="completed",
        conclusion="success",
        steps=[
            step("Workspace tests", "success"),
            step("Inline rule fixture tests", "success"),
            step("Test release signature policy with disposable keys", "skipped"),
        ],
    )


class CoverageTests(unittest.TestCase):
    def setUp(self):
        self.linux = job(1, "ubuntu")
        self.linux["steps"][2]["conclusion"] = "success"
        self.windows = job(2, "windows")
        self.pages = [dict(total_count=2, jobs=[j]) for j in (self.linux, self.windows)]

    def replay(self, *paths):
        return pilot["replay"](paths, self.pages, HEAD, 10, 2)

    def test_green_workspace_cannot_cover_a_skipped_fixture(self):
        self.windows["steps"][1]["conclusion"] = "skipped"
        checks = self.replay(SOURCE, FIXTURE)["checks"]
        self.assertEqual(len(checks), 5)
        self.assertEqual(
            [c for c in checks if c["outcome"] != "success"],
            [dict(target="windows-latest", step="Inline rule fixture tests", outcome="skipped")],
        )
        self.assertEqual(len(self.replay(FIXTURE)["checks"]), 3)
        self.assertTrue(all(c["outcome"] == "success" for c in self.replay(SOURCE)["checks"]))

    def test_failed_validation_is_not_an_omission(self):
        self.windows["conclusion"] = "failure"
        self.windows["steps"][0]["conclusion"] = "failure"
        self.windows["steps"][1]["conclusion"] = "skipped"
        results = [c["outcome"] for c in self.replay(SOURCE, FIXTURE)["checks"]]
        self.assertCountEqual(results, ["success"] * 3 + ["failure", "unknown"])

    def test_renamed_or_ambiguous_steps_and_unmapped_inputs(self):
        self.windows["steps"][1]["name"] = "CANARY"
        self.linux["steps"].append(self.linux["steps"][1])
        report = self.replay(FIXTURE, "CANARY")
        self.assertEqual(report["unmapped_paths"], 1)
        self.assertNotIn("CANARY", json.dumps(report))
        self.assertCountEqual(
            [c["outcome"] for c in report["checks"]], ["unknown"] * 2 + ["success"]
        )

    def test_loss_of_a_target_is_unknown_even_if_the_other_passes(self):
        self.windows["name"] = "another-job"
        report = self.replay("crates/lintpile-unreal/src/cpp/patterns/tests/unimplemented.cpp")
        self.assertEqual(
            [c["outcome"] for c in report["checks"] if c["target"] == "windows-latest"],
            ["unknown"],
        )

    def test_conflicting_fields_cannot_choose_a_conclusion(self):
        with self.assertRaises(ValueError):
            json.loads(
                '{"conclusion":"skipped","conclusion":"success"}', object_pairs_hook=pilot["unique"]
            )

    def test_partial_repeated_or_wrong_attempt_is_not_a_complete_inventory(self):
        for field, value in [
            ("id", 1),
            ("run_attempt", True),
            ("head_sha", "b" * 40),
            ("run_id", 20),
            ("run_attempt", 1),
            ("workflow_name", "Another workflow"),
            ("status", "in_progress"),
        ]:
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.pages[1]["jobs"] = [self.windows | {field: value}]
                self.replay(FIXTURE)
        self.pages.pop()
        with self.assertRaises(ValueError):
            self.replay(FIXTURE)
