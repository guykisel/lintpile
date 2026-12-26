"""No network, p4 executable or running server required."""

import hashlib
import io
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "experiments"))
import perforce_lab as lab


class PerforceLabTests(unittest.TestCase):
    def test_only_setup_downloads_and_never_replaces_existing_bytes(self):
        pins = {"Windows": ("test", {"tool": hashlib.sha256(b"verified").hexdigest()})}
        with (
            tempfile.TemporaryDirectory() as directory,
            patch.object(lab, "BIN", Path(directory)),
            patch.object(lab, "RELEASE", pins),
            patch.object(lab.platform, "system", return_value="Windows"),
            patch.object(lab.platform, "machine", return_value="AMD64"),
            patch.object(lab.urllib.request, "urlopen") as fetch,
        ):
            path = lab.BIN / "tool"
            with self.assertRaisesRegex(RuntimeError, "p4-setup"):
                lab.binaries()
            fetch.assert_not_called()
            fetch.return_value = io.BytesIO(b"unexpected")
            with self.assertRaisesRegex(RuntimeError, "SHA256"):
                lab.binaries(setup=True)
            self.assertFalse(path.exists())
            fetch.return_value = io.BytesIO(b"verified")
            lab.binaries(setup=True)
            fetch.reset_mock()
            lab.binaries(setup=True)
            path.write_bytes(b"local")
            with self.assertRaisesRegex(RuntimeError, "SHA256"):
                lab.binaries(setup=True)
            self.assertEqual(path.read_bytes(), b"local")
            fetch.assert_not_called()

    def test_client_environment_is_local(self):
        root = Path("fixture")
        port = "127.0.0.1:1234"
        with patch.dict(
            os.environ,
            {"P4PASSWD": "unused", "P4PORT": "other", "PWD": "other", "LINTPILE_CONFIG": "other"},
        ):
            env = lab.environment(root, port)
            self.assertEqual(env["P4PORT"], port)
            self.assertEqual(os.environ["P4PORT"], "other")
        for name in ("PWD", "P4PASSWD", "LINTPILE_CONFIG"):
            self.assertNotIn(name, env)
        for name in ("P4TRUST", "P4TICKETS", "P4ENVIRO", "P4EXTENSIONS"):
            self.assertEqual(Path(env[name]).parent, root)

    def test_server_requires_one_exact_identity_and_a_live_child(self):
        proc = Mock()
        proc.poll.return_value = None
        match = "... ServerID lab-one\n"
        for bad in ["", match.strip() + "more", match + match, "... ServerID lab-two"]:
            with self.assertRaisesRegex(RuntimeError, "identity"):
                lab.ready(proc, Mock(return_value=bad), "lab-one")
        lab.ready(proc, Mock(return_value=match), "lab-one")
        proc.poll.side_effect = [None, 1]
        with self.assertRaisesRegex(RuntimeError, "identity"):
            lab.ready(proc, Mock(return_value=match), "lab-one")

    def test_mismatch_removes_workspace_without_bootstrapping_or_stopping_listener(self):
        with (
            patch.object(lab, "binaries"),
            patch.object(subprocess, "Popen") as start,
            patch.object(subprocess, "run") as run,
        ):
            child = start.return_value
            child.poll.return_value = None
            run.return_value.stdout = "... ServerID wrong\n"
            with self.assertRaisesRegex(RuntimeError, "identity"), lab.workspace():
                self.fail("unexpected workspace")
            self.assertEqual(run.call_count, 2)
            self.assertEqual(run.call_args.args[0][-2:], ["-ztag", "info"])
            self.assertFalse(start.call_args.kwargs["cwd"].exists())
            child.kill.assert_called_once()
            child.wait.assert_called_once()

    def test_experiment_failure_stops_child_and_removes_data(self):
        with (
            patch.object(lab, "binaries"),
            patch.object(lab, "ready"),
            patch.object(subprocess, "Popen") as start,
            patch.object(subprocess, "run"),
        ):
            child = start.return_value
            child.poll.return_value = None
            with (
                self.assertRaisesRegex(ValueError, "interrupted"),
                lab.workspace() as (work, env, _),
            ):
                self.assertTrue(work.is_dir())
                self.assertTrue(env["P4PORT"].startswith("127.0.0.1:"))
                raise ValueError("interrupted")
            self.assertFalse(start.call_args.kwargs["cwd"].parent.exists())
            child.kill.assert_called_once()
            child.wait.assert_called_once()
