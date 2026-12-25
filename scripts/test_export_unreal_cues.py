"""Synthetic UE 5.9 command output; no engine or project data required."""

import unittest
from io import BytesIO

from export_unreal_cues import capture_lines, feature_states, routes, scan_roots


class CueTests(unittest.TestCase):
    def test_runtime_only_and_expanded_extra_directory(self):
        runtime = (
            'RuntimeGameplayCueObjectLibrary=(Paths=("/Game/Base","/Pack/Extra"),'
            "CueSet=\"/Script/GameplayAbilities.GameplayCueSet'Manager.Set'\","
            "bHasBeenInitialized=True)"
        )
        preview = runtime.replace("Runtime", "Editor")
        self.assertEqual(
            scan_roots([runtime, preview], "Manager.Set"), ["/Game/Base", "/Pack/Extra"]
        )
        for lines in (
            [preview],
            [runtime, runtime],
            [runtime.replace("True", "False")],
            [runtime.replace("Manager.Set", "Other.Set")],
        ):
            with self.assertRaises(ValueError):
                scan_roots(list(lines), "Manager.Set")

    def test_registration_is_not_activation(self):
        rows = [
            ",Plugin,State",
            ",Pack,Registered",
            ",Tools,Installed",
            "Total Game Feature Plugins: 2",
        ]
        self.assertEqual(feature_states(rows), {"Pack": "Registered", "Tools": "Installed"})
        for broken in (rows[:-1], rows[:2] + rows[1:], rows[:2] + rows[3:]):
            with self.assertRaises(ValueError):
                feature_states(broken)

    def test_inherited_routes_use_the_printed_index(self):
        prefix = "LogAbilitySystem: Warning:    GameplayCue."
        entries = [("GameplayCue.Fire", "/Pack/F.F_C")]
        lines = [prefix + "Fire -> 0", prefix + "Fire.Blue -> 0", prefix + "Water -> unmapped"]
        self.assertEqual(
            routes(lines, entries),
            {
                "GameplayCue.Fire": "/Pack/F.F_C",
                "GameplayCue.Fire.Blue": "/Pack/F.F_C",
                "GameplayCue.Water": None,
            },
        )
        for broken in (
            lines[1:],
            lines + lines,
            lines + [prefix + "Firearm -> 0"],
            lines + [prefix + "Bad -> 2"],
            lines + [prefix + "Bad -> index not found"],
        ):
            with self.assertRaises(ValueError):
                routes(broken, entries)

    def test_capture_ignores_later_commandlet_summary(self):
        stream = BytesIO(b"one\r\ntwo\r\nLogPython: Lintpile cue capture complete\r\nother\n")
        self.assertEqual(capture_lines(stream), ["one", "two"])
