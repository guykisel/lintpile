"""Synthetic native records and a shared exporter/consumer fixture. No editor required."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path, PureWindowsPath
from unittest.mock import patch

from export_unreal_cook_preview import destination, export
from prepare_unreal_cook_preview import prepare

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
    f'LogInit: Command Line:  "C:\\scratch\\Probe\\Probe.uproject" {ARGS}\n'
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

    def test_printed_plus_is_not_a_selector_separator(self):
        for leaf in ["Example++", "Grid+1", "X+Y+Z"]:
            name = "/Tools/" + leaf
            body = BODY.replace("/Tools/Grid", name)
            self.write(body)
            report = export(PLAN, self.log, self.stdout, TOKEN, "r7", 0)
            self.assertEqual(report["rows"][1]["package"], name)
            self.write(body, stdout=BODY)
            with self.assertRaisesRegex(ValueError, "disagree"):
                export(PLAN, self.log, self.stdout, TOKEN, "r7", 0)
        for name in ["/Tools/+Grid", "/Tools/A+/B", "/Tools/Grid+/Game/X", "/Tools/Grid+.X"]:
            self.write(BODY.replace("/Tools/Grid", name))
            with self.assertRaisesRegex(ValueError, "malformed"):
                export(PLAN, self.log, self.stdout, TOKEN, "r7", 0)
        self.write(BODY.replace("-Package=/Game/Arena", "-Package=/Game/Arena++"))
        with self.assertRaisesRegex(ValueError, "unsupported command"):
            export(PLAN, self.log, self.stdout, TOKEN, "r7", 0)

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

    def test_isolation_is_bound_to_project_and_capture(self):
        directory = f"C:/scratch/CookPreview-{TOKEN}"
        output = f"-OutputDir={directory}/[Platform]"
        for replacement in [
            "",
            "-OutputDir=C:/scratch/Probe/Saved/Cooked/[Platform] ",
            output.replace(TOKEN, "b" * 32) + " ",
            output + " " + output + " ",
            output + "/../other ",
            output.replace("[Platform]", "Windows") + " ",
        ]:
            with self.subTest(replacement=replacement), self.assertRaises(ValueError):
                self.write(BODY.replace(output + " ", replacement))
                export(PLAN, self.log, self.stdout, TOKEN, "r7", 0)
        for change in [BODY.replace("capture.log", "other.log"), BODY.replace("C:/", "D:/")]:
            self.write(change)
            with self.assertRaises(ValueError):
                export(PLAN, self.log, self.stdout, TOKEN, "r7", 0)

    def test_refuse_ambiguous_project_paths(self):
        for name in ["Probe", "C:/a/../b", "C:/two words", f"C:/cookpreview-{TOKEN}"]:
            with self.subTest(name=name), self.assertRaises(ValueError):
                destination(PureWindowsPath(name) / "Probe.uproject", TOKEN)

    @unittest.skipUnless(sys.platform == "win32", "native Windows reservation")
    def test_reservation_cannot_reuse_an_existing_directory(self):
        project = self.log.parent.resolve() / "Probe" / "Probe.uproject"
        project.parent.mkdir()
        project.write_text("{}", encoding="utf-8")
        original = project.parent / "Saved/Cooked/Windows/Probe/Metadata/CookedSettings.txt"
        original.parent.mkdir(parents=True)
        original.write_bytes(b"keep")
        with patch("prepare_unreal_cook_preview.uuid.uuid4") as uuid:
            uuid.return_value.hex = TOKEN
            root = project.parent.parent / f"CookPreview-{TOKEN}"
            with self.assertRaises(ValueError):
                prepare(project, "/Game/Arena -OutputDir=elsewhere", False)
            with patch.object(Path, "resolve", return_value=project.parent / "Other.uproject"):
                with self.assertRaises(ValueError):
                    prepare(project, "/Game/Arena", False)
            self.assertFalse(root.exists())
            prepared = prepare(project, "/Game/Arena", True)
            self.assertEqual(list(root.iterdir()), [])
            self.assertEqual(prepared["directory"], root.as_posix())
            expected = ARGS.replace("C:/scratch", root.parent.as_posix()).replace(
                "-Package=", "-CookSinglePackageNoRefs -Package="
            )
            self.assertEqual(prepared["argv"], [str(project), *expected.split()])
            with self.assertRaises(FileExistsError):
                prepare(project, "/Game/Arena", False)
            self.assertEqual(original.read_bytes(), b"keep")
            self.assertEqual(list(root.iterdir()), [])
