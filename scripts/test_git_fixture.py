"""A passing test must not replace the contributor's index or shared config."""

import os
import shutil
import subprocess
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from git_fixture import isolated_git
from scan_repo import sync
from setup_corpus import ROOT, git


class LinkedCaller(unittest.TestCase):
    def setUp(self):
        self.enterContext(isolated_git())
        self.assertNotIn("GIT_DIR", os.environ)
        self.assertNotIn("GIT_INDEX_FILE", os.environ)
        self.root = Path(self.enterContext(TemporaryDirectory())).resolve()
        self.main = self.root / "main"
        self.link = self.root / "linked"
        self.sample = self.root / "sample"
        self.sample.mkdir()
        (self.sample / "marker").write_bytes(b"sample")
        git(self.root, "init", "--quiet", "--template=", "main")
        git(self.main, "config", "user.name", "Fixture")
        git(self.main, "config", "user.email", "fixture@example.invalid")
        git(self.main, "commit", "--quiet", "--allow-empty", "-m", "base")
        git(self.main, "worktree", "add", "--quiet", "-b", "linked", str(self.link))
        (self.link / "keep").write_bytes(b"staged")
        git(self.link, "add", "keep")
        (self.link / "keep").write_bytes(b"unstaged")
        self.metadata = Path(git(self.link, "rev-parse", "--absolute-git-dir"))
        self.before = self.snapshot()

    def snapshot(self):
        return [
            path.read_bytes()
            for path in (self.main / ".git/config", self.metadata / "HEAD", self.metadata / "index")
        ]

    def check_caller(self):
        self.assertEqual(self.snapshot(), self.before)
        self.assertEqual(git(self.link, "show", ":keep"), "staged")
        self.assertEqual((self.link / "keep").read_bytes(), b"unstaged")
        self.assertEqual(git(self.main, "status", "--porcelain"), "")

    def test_direct_fixture(self):
        alternate = self.root / "alternate"
        alternate.write_bytes((self.metadata / "index").read_bytes())
        with patch.dict(os.environ, GIT_DIR=str(self.metadata), GIT_INDEX_FILE=str(alternate)):
            with isolated_git():
                git(self.sample, "init", "--quiet")
                self.assertEqual(
                    Path(git(self.sample, "rev-parse", "--show-toplevel")), self.sample
                )
                git(self.sample, "add", "marker")
            self.assertEqual(os.environ["GIT_DIR"], str(self.metadata))
        self.check_caller()
        self.assertEqual(alternate.read_bytes(), self.before[2])

    def test_sample_sync_refuses_redirects(self):
        cache = self.root / "cache"
        url = self.main.as_uri()
        for existing in (False, True):
            if existing:
                sample, _ = sync(cache, url, "HEAD")
                self.assertEqual(Path(git(sample, "rev-parse", "--show-toplevel")), sample)
            for key, path in {
                "GIT_DIR": self.metadata,
                "GIT_COMMON_DIR": self.main / ".git",
                "GIT_WORK_TREE": self.link,
                "GIT_INDEX_FILE": self.metadata / "index",
                "GIT_OBJECT_DIRECTORY": self.main / ".git/objects",
                "GIT_CONFIG": self.main / ".git/config",
                "GIT_SHALLOW_FILE": self.metadata / "shallow",
            }.items():
                with self.subTest(existing=existing, key=key):
                    with (
                        patch.dict(os.environ, {key: str(path)}),
                        self.assertRaisesRegex(ValueError, key),
                    ):
                        sync(cache, url, "HEAD")
                    self.check_caller()

    @unittest.skipUnless(shutil.which("hk"), "hk is available in mise run verify")
    def test_pre_push_workspace_tests(self):
        # Keep the real step configuration; substitute a tiny fixture for the Rust suite.
        config = (ROOT / "hk.pkl").read_text(encoding="utf-8")
        command = "cargo nextest run --locked --workspace"
        self.assertEqual(config.count(command), 1)
        probe = "git -C ../sample init -q && git -C ../sample add marker"
        for failure in (False, True):
            with self.subTest(failure=failure):
                marker = "failure" if failure else "success"
                (self.sample / "marker").write_text(marker, encoding="utf-8")
                (self.link / "hk.pkl").write_text(
                    config.replace(command, probe + (" && exit 17" if failure else "")),
                    encoding="utf-8",
                )
                result = subprocess.run(
                    ["hk", "run", "pre-push", "--all", "--step", "cargo-test"],
                    cwd=self.link,
                    env={**os.environ, "GIT_DIR": str(self.metadata)},
                    capture_output=True,
                    timeout=30,
                )
                self.check_caller()
                self.assertEqual(result.returncode != 0, failure, result.stderr)
                self.assertEqual(git(self.sample, "show", ":marker"), marker)
