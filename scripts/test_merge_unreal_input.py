"""Independent contributor receipts must survive even when they carry no rows."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from merge_unreal_input import assemble, load

CORE = "/Game/Input/Base.Base"
DLC = "/Game/DLC/Overlay.Overlay"
JUMP = "/Game/Input/Jump.Jump"
DASH = "/Game/Input/Dash.Dash"


def context(path, action, key):
    return {
        "path": path,
        "mappings": [
            {
                "action": action,
                "key": key,
                "device": "gamepad",
                "value_type": "Boolean",
                "modifiers": [],
                "triggers": [],
            }
        ],
    }


class MergeTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.core, self.dlc, self.empty = [
            self.root / name for name in ("core.json", "dlc.json", "optional.json")
        ]
        self.parts = [self.core, self.dlc, self.empty]
        self.plan = {
            "active": [CORE, DLC],
            "required": [JUMP, DASH],
            "mode": "Arena",
            "target": "Windows",
            "device": "gamepad",
            "revision": "build-42",
            "complete": True,
        }
        self.schedule: dict = {
            "engine": "5.9",
            "plan": self.plan,
            "contributors": {"core.json": [CORE], "dlc.json": [DLC], "optional.json": []},
        }
        self.base = context(CORE, JUMP, "Gamepad_FaceButton_Bottom")
        self.overlay = context(DLC, DASH, "Gamepad_FaceButton_Right")
        self.write(self.core, [self.base])
        self.write(self.dlc, [self.overlay])
        self.write(self.empty, [])

    def write(self, path, rows):
        data = {
            "version": 1,
            "engine": "5.9",
            "plan": {**self.plan, "active": [row["path"] for row in rows]},
            "contexts": rows,
        }
        path.write_text(json.dumps(data), encoding="utf-8")

    def test_order_and_last_binding_removed(self):
        expected = {
            "version": 1,
            "engine": "5.9",
            "plan": self.plan,
            "contexts": [self.overlay, self.base],
        }
        for parts in [self.parts, self.parts[::-1]]:
            self.assertEqual(assemble(self.schedule, parts), expected)
        self.write(self.dlc, [{"path": DLC, "mappings": []}])
        updated = assemble(self.schedule, self.parts)
        self.assertEqual(updated["contexts"], [{"path": DLC, "mappings": []}, self.base])
        self.assertEqual(updated["plan"]["required"], [JUMP, DASH])

    def test_missing_duplicate_and_exchanged_contributors(self):
        for parts in [self.parts[:2], self.parts + [self.empty], [self.core, self.dlc, self.core]]:
            with self.assertRaisesRegex(ValueError, "filename"):
                assemble(self.schedule, parts)
        with self.assertRaisesRegex(ValueError, "at least one"):
            assemble({**self.schedule, "contributors": {}}, [])
        self.write(self.core, [self.overlay])
        self.write(self.dlc, [self.base])
        with self.assertRaisesRegex(ValueError, "scope"):
            assemble(self.schedule, self.parts)

    def test_schedule_must_be_independent_and_complete(self):
        for override in [
            {"complete": False},
            {"revision": ""},
            {"target": ""},
            {"active": [CORE, CORE, DLC]},
        ]:
            with self.subTest(override=override), self.assertRaises(ValueError):
                assemble({**self.schedule, "plan": {**self.plan, **override}}, self.parts)
        schedules = {**self.schedule["contributors"], "CORE.json": []}
        with self.assertRaisesRegex(ValueError, "ambiguous"):
            assemble({**self.schedule, "contributors": schedules}, self.parts)

    def test_assignments_and_rows_are_independent(self):
        for scope in [[], [CORE], [DLC, DLC]]:
            schedule = {
                **self.schedule,
                "contributors": {**self.schedule["contributors"], "dlc.json": scope},
            }
            with self.assertRaisesRegex(ValueError, "assign"):
                assemble(schedule, self.parts)
        part = load(self.dlc)
        for rows in [[], [self.base], [self.overlay, self.overlay]]:
            self.dlc.write_text(json.dumps({**part, "contexts": rows}), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "context rows"):
                assemble(self.schedule, self.parts)

    def test_even_empty_contributors_must_match_the_plan(self):
        empty = load(self.empty)
        for field, value in [
            ("target", "Linux"),
            ("device", "keyboard"),
            ("mode", "Menu"),
            ("revision", "build-41"),
            ("complete", False),
            ("complete", 1),
            ("required", [JUMP]),
        ]:
            with (
                self.subTest(field=field, value=value),
                self.assertRaisesRegex(ValueError, "plan mismatch"),
            ):
                self.empty.write_text(
                    json.dumps({**empty, "plan": {**empty["plan"], field: value}}), encoding="utf-8"
                )
                assemble(self.schedule, self.parts)
        for change in [{"engine": "5.8"}, {"version": True}, {"version": 2}]:
            self.empty.write_text(json.dumps({**empty, **change}), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "v1 export"):
                assemble(self.schedule, self.parts)

    def test_command_refuses_overwrites_and_ambiguous_json(self):
        schedule = self.root / "schedule.json"
        output = self.root / "Arena.unreal-input.json"
        cmd = [
            sys.executable,
            "-I",
            "-B",
            Path(__file__).with_name("merge_unreal_input.py"),
            schedule,
            output,
            *self.parts,
        ]
        schedule.write_text(json.dumps(self.schedule), encoding="utf-8")
        self.empty.write_bytes(b'{"contexts":[],"contexts":[]}')
        failure = subprocess.run(cmd, capture_output=True, timeout=15)
        self.assertEqual(failure.returncode, 2)
        self.assertIn(b"duplicate JSON field", failure.stderr)
        self.assertFalse(output.exists())
        self.write(self.empty, [])
        subprocess.run(cmd, check=True, timeout=15)
        original = output.read_bytes()
        self.assertEqual(json.loads(original), assemble(self.schedule, self.parts))
        self.write(self.dlc, [{"path": DLC, "mappings": []}])
        self.assertEqual(subprocess.run(cmd, capture_output=True, timeout=15).returncode, 2)
        self.assertEqual(output.read_bytes(), original)
