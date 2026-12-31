"""Offline sync tests using a temporary Git remote."""

import argparse
import io
import os
import subprocess
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from git_fixture import isolated_git
from scan_repo import git, main, repository, sync


class ScanRepoTests(unittest.TestCase):
    def test_repository(self):
        url = "https://github.com/example/project.git"
        self.assertEqual(repository("example/project"), url)
        self.assertEqual(repository(url), url)
        for case, value in [
            ("file URL", "file:///local"),
            ("userinfo", "https://user@example.org/project"),
            ("option", "--help"),
            ("relative path", "../local"),
        ]:
            with self.subTest(case=case), self.assertRaises(argparse.ArgumentTypeError):
                repository(value)

    def test_config_override_refused_before_build_or_sync(self):
        for value in ("../outside/lintpile.toml", ""):
            with (
                self.subTest(value=value),
                patch.dict(os.environ, LINTPILE_CONFIG=value),
                patch("sys.argv", ["scan_repo.py", "example/probe"]),
                patch("sys.stderr", new_callable=io.StringIO) as errors,
                patch("scan_repo.subprocess.run") as run,
                patch("scan_repo.sync") as sync_sample,
            ):
                with self.assertRaises(SystemExit) as refused:
                    main()
                self.assertEqual(refused.exception.code, 2)
                self.assertIn("Unset LINTPILE_CONFIG", errors.getvalue())
                run.assert_not_called()
                sync_sample.assert_not_called()

    def test_rule_directory_does_not_redirect_sample(self):
        with (
            TemporaryDirectory() as temp,
            patch.dict(os.environ, LINTPILE_RULE_DIRS="rules"),
            patch("sys.argv", ["scan_repo.py", "example/probe"]),
            patch("sys.stderr", new_callable=io.StringIO),
            patch("scan_repo.subprocess.run") as run,
            patch("scan_repo.sync", return_value=(Path(temp), "fixture")),
        ):
            os.environ.pop("LINTPILE_CONFIG", None)
            (Path(temp) / "lintpile.toml").write_bytes(b"")
            run.return_value.returncode = 0
            self.assertEqual(main(), 0)
            self.assertEqual(run.call_args.kwargs["cwd"], Path(temp))
            for arg in ("check", "--no-cache", "--no-telemetry"):
                self.assertIn(arg, run.call_args.args[0])

    def test_refresh_pin_and_protect(self):
        with TemporaryDirectory() as parent:
            index = Path(parent) / "caller.index"
            with patch.dict(os.environ, GIT_INDEX_FILE=str(index)):
                self.check_sync()
                self.assertEqual(os.environ["GIT_INDEX_FILE"], str(index))
            self.assertFalse(index.exists())

    def check_sync(self):
        with isolated_git(), TemporaryDirectory(prefix="repo sync ") as temp:
            remote = Path(temp) / "remote"
            cache = Path(temp) / "cache"
            git(Path(temp), "init", "--quiet", "remote")
            git(remote, "config", "user.name", "Fixture")
            git(remote, "config", "user.email", "fixture@example.org")
            url = remote.as_uri()

            def publish(content):
                (remote / "sample.txt").write_bytes(content)
                git(remote, "add", "sample.txt")
                git(remote, "commit", "--quiet", "--no-gpg-sign", "-m", "fixture")
                return git(remote, "rev-parse", "HEAD")

            first = publish(b"first\n")
            git(remote, "tag", "initial")
            root, revision = sync(cache, url, "HEAD")
            self.assertEqual(first, revision)
            second = publish(b"second\n")
            self.assertEqual(sync(cache, url, "HEAD"), (root, second))
            self.assertEqual((root / "sample.txt").read_bytes(), b"second\n")
            self.assertEqual(sync(cache, url, "initial"), (root, first))
            self.assertEqual(sync(cache, url, second), (root, second))
            with self.assertRaises(subprocess.CalledProcessError):
                sync(cache, url, "missing-branch")
            with self.assertRaises(ValueError):
                sync(cache, url, "main:other")
            (root / "sample.txt").write_bytes(b"local change\n")
            with self.assertRaisesRegex(ValueError, "modified sample"):
                sync(cache, url, "initial")
            self.assertEqual((root / "sample.txt").read_bytes(), b"local change\n")


if __name__ == "__main__":
    unittest.main()
