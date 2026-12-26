"""Synthetic C++ and UE editor output, no engine installation required."""

import unittest
from io import BytesIO

from export_unreal_collision import aliases, capture, responses, settings


class CollisionTests(unittest.TestCase):
    def test_only_direct_custom_aliases(self) -> None:
        text = """#pragma once
/**
#define SKIP ECC_GameTraceChannel2
*/
// #define UNUSED ECC_GameTraceChannel5
#define VIEW ECC_Visibility
# define USE ECC_GameTraceChannel1 // not the channel name
"""
        self.assertEqual(aliases(text), [{"name": "USE", "line": 7, "slot": 1}])
        for bad in [
            "#if A",
            "// \\",
            "/*",
            "/* */ extra",
            "#undef USE",
            "#define VIEW ECC_GameTraceChannel4",
        ]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                aliases(text + bad)

    def test_fiftieth_channel(self) -> None:
        self.assertEqual(aliases("#define END ECC_GameTraceChannel50")[0]["slot"], 50)
        self.assertEqual(aliases("#define PAST ECC_GameTraceChannel51"), [])

    def test_resolved_channels(self) -> None:
        row = (
            ' DefaultChannelResponses(0)=(Channel=ECC_GameTraceChannel2,bTraceType=True,Name="Use")'
        )
        redirect = ' CollisionChannelRedirects(0)=(OldName="Old",NewName="Use")'
        self.assertEqual(settings([row, redirect]), ({2: "Use"}, [{"old": "Old", "new": "Use"}]))
        for bad in [[row, row], [row, redirect[:-1]], [row[:-1]], []]:
            with self.assertRaises(ValueError):
                settings(bad)

    def test_response_groups_require_exact_summary_and_slot(self) -> None:
        rows = []
        for response, names in [("Block", ["Pawn"]), ("Ignore", ["Floor"]), ("Overlap", [])]:
            rows.extend(names)
            rows.extend(
                [
                    "-" * 70,
                    f"Found {len(names)} profiles with '{response}' response to channel 'ECC_GameTraceChannel1' ('Use')",
                ]
            )
        lines = [f"LogCollisionCommands: {row}" for row in rows]
        self.assertEqual(
            responses(lines, 1, "Use"),
            [{"name": "Pawn", "response": "Block"}, {"name": "Floor", "response": "Ignore"}],
        )
        for bad in [lines[1:], lines[:-1], lines + lines]:
            with self.assertRaises(ValueError):
                responses(bad, 1, "Use")
        with self.assertRaises(ValueError):
            responses(lines, 2, "Use")

    def test_exclude_prior_console_output(self) -> None:
        log = BytesIO(b"old\n")

        class Fake:
            @staticmethod
            def log(marker: str) -> None:
                pos = log.tell()
                log.write(f"live\nLogPython: {marker}\n".encode())
                log.seek(pos)

        self.assertEqual(capture(Fake, log, [], "settings"), ["live"])
