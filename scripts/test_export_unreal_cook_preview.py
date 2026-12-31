"""Synthetic native records and a shared exporter/consumer fixture. No editor required."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from export_unreal_cook_preview import export

DOC = (Path(__file__).resolve().parents[1] / "docs/unreal-cook-preview.md").read_text(
    encoding="utf-8"
)
SAMPLE = json.loads(DOC.split("```json\n")[1].split("```")[0])
PLAN = {key: SAMPLE[key] for key in ("planned", "allowed")}
TOKEN = SAMPLE["capture"]
STAMP = "[2026.12.31-12.00.00:123][  0]"
START = "LogInit: Executing Class /Script/UnrealEd.CookCommandlet"
ROOT = "LogCookList: Display: /Game/Arena, Instigator: CommandLinePackage"
LINK = "LogCookList: Display: /Tools/Grid, Instigator: /Game/Arena -> HardDependency"
END = "LogCore: Engine exit requested (reason: Commandlet CookCommandlet_0 finished execution (result 0))"
OK = "LogInit: Display: Success - 0 error(s), 0 warning(s)"
EXIT = "LogExit: Exiting."
TAIL = STAMP + "Log file closed, 12/31/26 04:00:01\n"
ARGS = DOC.split("```text\n")[1].splitlines()[0]
BODY = (
    f"LogInit: Engine Version: {SAMPLE['planned']['engine']}\n"
    f'LogInit: Command Line:  "C:\\Test Game\\Probe.uproject" {ARGS}\n'
    + "".join(STAMP + msg + "\n" for msg in [START, ROOT, LINK, END, OK, EXIT])
)


class PreviewTests(unittest.TestCase):
    def setUp(self):
        root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.log = root / "capture.log"
        self.stdout = root / "stdout"
        self.plan = root / "plan.json"
        self.output = root / "run.unreal-cook-preview.json"
        self.write()

    def write(self, body=BODY, stdout=None, tail=TAIL):
        log = "\ufeffLog file open, 12/31/26 04:00:00\n" + body + tail
        self.log.write_bytes(log.replace("\n", "\r\n").encode())
        self.stdout.write_bytes((stdout if stdout is not None else body).encode())

    def test_isolated_export_matches_cli_fixture_and_wont_replace_it(self):
        script = Path(__file__).with_name("export_unreal_cook_preview.py")
        cmd = [
            sys.executable,
            "-I",
            "-B",
            script,
            self.plan,
            self.log,
            self.stdout,
            self.output,
            "--capture",
            TOKEN,
            "--revision",
            "r7",
            "--exit-code",
            "0",
        ]
        self.plan.write_bytes(b'{"allowed":{},"planned":{},"planned":{}}')
        rejected = subprocess.run(cmd, capture_output=True, timeout=10)
        self.assertIn(b"duplicate JSON field", rejected.stderr)
        self.assertFalse(self.output.exists())
        self.plan.write_text(json.dumps(PLAN), encoding="utf-8")
        self.write(stdout=BODY.replace(":123]", ":124]"))
        subprocess.run(cmd, check=True, timeout=10)
        self.assertEqual(json.loads(self.output.read_bytes()), SAMPLE)
        self.output.write_bytes(b"previous")
        self.assertNotEqual(subprocess.run(cmd, capture_output=True, timeout=10).returncode, 0)
        self.assertEqual(self.output.read_bytes(), b"previous")

    def test_framing_is_not_substring_search(self):
        for before, after in [
            (OK, "LogOther: " + OK),
            (OK, OK + " later"),
            (OK, OK.replace("0 warning", "1 warning")),
            (END, "LogOther: sample\u2028" + STAMP + END),
            (EXIT, ""),
            (START, START + "\n" + STAMP + START),
            (LINK, LINK + "\n" + STAMP + LINK),
            (LINK, "LogOther: " + LINK),
            (LINK, LINK.replace(", Instigator:", "")),
            (ROOT, ""),
            ("-CookList ", ""),
            ("-Package=", "-CookAll -Package="),
            (TOKEN, "a" * 32),
        ]:
            with self.subTest(before=before, after=after), self.assertRaises(ValueError):
                self.write(BODY.replace(before, after))
                export(PLAN, self.log, self.stdout, TOKEN, "r7", 0)
        for tail in ["", TAIL[:-1], TAIL[:-5] + "\n", TAIL + TAIL, TAIL + "another run\n"]:
            with self.subTest(tail=tail), self.assertRaises(ValueError):
                self.write(tail=tail)
                export(PLAN, self.log, self.stdout, TOKEN, "r7", 0)

    def test_stream_disagreement_and_external_run_facts(self):
        for stdout in [
            BODY.replace(LINK, ""),
            BODY.replace("HardDependency", "SoftDependency"),
            BODY.replace(TOKEN, "a" * 32),
            BODY + BODY,
        ]:
            self.write(stdout=stdout)
            with self.assertRaises(ValueError):
                export(PLAN, self.log, self.stdout, TOKEN, "r7", 0)
        self.write()
        for rev, code in [("r8", 0), ("r7", 1)]:
            with self.assertRaises(ValueError):
                export(PLAN, self.log, self.stdout, TOKEN, rev, code)
