"""Exercise the documented checker as well as individual generation records."""

import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import check_unreal_cells as cells

DOC = (
    (Path(__file__).resolve().parents[1] / "docs/unreal-cook-selection.md")
    .read_text(encoding="utf8")
    .split("## Check World Partition assignments")[1]
)
RAW = DOC.split("```text\n")[1].split("```")[0].encode()
REPORT = DOC.split("```json\n")[1].split("```")[0]
WORLD = "/Game/Lake"
CELL = WORLD + "/_Generated_/" + "0" * 24 + "1"


class Cells(unittest.TestCase):
    def setUp(self):
        self.report = json.loads(REPORT)

    def issues(self):
        return cells.compare(RAW, self.report, "cook-42", "Windows")

    def test_example_and_swap(self):
        with tempfile.TemporaryDirectory() as folder:
            log = Path(folder) / "generation.log"
            log.write_bytes(RAW)
            evidence = Path(folder) / "evidence.json"

            def run(report, code):
                evidence.write_bytes(report.encode())
                result = subprocess.run(
                    [
                        sys.executable,
                        "-I",
                        cells.__file__,
                        str(log),
                        str(evidence),
                        "--invocation",
                        "cook-42",
                        "--target",
                        "Windows",
                    ],
                    capture_output=True,
                    timeout=20,
                )
                self.assertEqual(result.returncode, code, result.stderr)
                return result

            self.assertEqual(json.loads(run(REPORT, 0).stdout), {"issues": []})
            self.report["exports"] = {WORLD: ["Pier_2"], CELL: ["Sun"]}
            expected = [
                f"Pier_2: exported in {WORLD}, logged in {CELL}",
                f"Sun: exported in {CELL}, logged in {WORLD}",
            ]
            self.assertEqual(json.loads(run(json.dumps(self.report), 1).stdout)["issues"], expected)
            self.assertIn(
                b"duplicate JSON field",
                run(REPORT.replace('"Sun":', '"Sun":null,"Sun":'), 2).stderr,
            )

    def test_older_rows_and_framing(self):
        older = (
            RAW.replace(b"[+] /Game/", b"Actor Path: /Game/")
            .replace(b"|- Package:", b"|- Actor Package:")
            .replace(b" |   |- Editor Only: 0\n", b"")
            .replace(
                b"[+] Content of Cell", b"[+] Content of Grid Level 0\n |- [+] Content of Cell"
            )
        )
        expected = cells.parse(RAW)
        for data in [older, RAW, b"\xef\xbb\xbf" + RAW.replace(b"\n", b"\r\n")]:
            self.assertEqual(cells.parse(data), expected)
        self.assertEqual(
            cells.parse(older.replace(self.report["sources"]["Pier_2"].encode(), WORLD.encode()))
            .actors["Pier_2"]
            .source,
            WORLD,
        )

    def test_reject_partial_or_ambiguous(self):
        for bad in [RAW[:i] for i in range(len(RAW))] + [
            RAW + RAW,
            RAW + b"\xff\n",
            RAW.replace(b"\n", b"\r\n", 1),
            RAW.replace(b"Count: 1", b"Count: 0"),
            RAW.replace(b"Editor Only: 0", b"Editor Only: 1"),
            RAW.replace(b"Pier_2", b"Sun"),
            RAW.replace(b"Pier_2", b"Pier?"),
            RAW.replace(b"Lake/A/", b"Other/A/"),
            RAW.replace(b"00001)", b"0001)"),
            RAW.replace(b"|- Package:", b"|- Other:"),
            RAW + b" |- Package: /Game/Lake\n",
        ]:
            with self.assertRaises(ValueError):
                cells.parse(bad)

    def test_scope_and_ambiguity(self):
        for field in self.report:
            with self.assertRaises(ValueError):
                cells.compare(RAW, {**self.report, field: "wrong"}, "cook-42", "Windows")
        self.report["exports"][WORLD].append("Pier_2")
        with self.assertRaisesRegex(ValueError, "ambiguous export"):
            self.issues()

    def test_missing_is_not_empty(self):
        del self.report["sources"]["Pier_2"]
        del self.report["exports"][CELL]
        self.assertEqual(
            self.issues(), [f"no output evidence: {CELL}", "Pier_2: no source evidence"]
        )
        self.report["exports"][CELL] = ["Other"]
        self.assertEqual(
            self.issues(),
            [
                "Other: not in generation log",
                "Pier_2: no source evidence",
                f"Pier_2: not in supplied exports for {CELL}",
            ],
        )

    def test_spelling_not_normalized(self):
        raw = RAW.replace(b"/Lake/A/", b"/lake/A/")
        self.report["log_sha256"] = hashlib.sha256(raw).hexdigest()
        saved, world = cells.compare(raw, self.report, "cook-42", "Windows")
        self.assertIn("/Lake/A/", saved)
        self.assertIn("/lake/A/", saved)
        self.assertIn("spelling", world)

    def test_empty_cell_is_still_a_destination(self):
        extra = CELL[:-1] + "2"
        heading = f"[+] Content of Cell Lake_Empty ({extra[-25:]})\n |- Actor Count: 0\n".encode()
        raw = RAW + heading
        self.report["log_sha256"] = hashlib.sha256(raw).hexdigest()
        self.assertEqual(
            cells.compare(raw, self.report, "cook-42", "Windows"), [f"no output evidence: {extra}"]
        )
        self.report["exports"][extra] = []
        self.assertEqual(cells.compare(raw, self.report, "cook-42", "Windows"), [])
        with self.assertRaisesRegex(ValueError, "duplicate destination"):
            cells.parse(raw + heading)
