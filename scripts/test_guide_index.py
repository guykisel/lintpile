"""Regression cases for the repository guide index check."""

import tempfile
import unittest
from pathlib import Path

from check_guide_index import check


class GuideIndexTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "README.md").write_text("[Index](docs/README.md)", encoding="utf-8")
        docs = self.root / "docs"
        docs.mkdir()
        self.index = docs / "README.md"
        self.index.write_text("# Guides\n[CLI](cli.md#running-checks)", encoding="utf-8")
        self.guide = docs / "cli.md"

    def test_only_real_headings_resolve(self):
        for example in [
            "",
            "```text\n## Running checks\n```\n",
            "  ~~~~\n~~~\n## Running checks\n~~~~~\n",
        ]:
            with self.subTest(example=example):
                self.guide.write_text(example + "## Running scans", encoding="utf-8")
                self.assertEqual(
                    list(check(self.root)),
                    ["docs/README.md:2: no plain section heading for 'cli.md#running-checks'"],
                )
                self.guide.write_text(example + "## Running checks", encoding="utf-8")
                self.assertEqual(list(check(self.root)), [])

    def test_only_exact_local_names(self):
        self.guide.touch()
        for link in ["CLI.md", "../README.md", "gone.md", "https://example.org/cli.md"]:
            with self.subTest(link=link):
                self.index.write_text(f"[Guide]({link})", encoding="utf-8")
                self.assertEqual(
                    list(check(self.root)), [f"docs/README.md:1: no local guide for {link!r}"]
                )

    def test_examples_cannot_supply_required_links(self):
        for text in ["", "```\n[CLI](cli.md)\n```", "[Guide](a(b).md)"]:
            self.index.write_text(text, encoding="utf-8")
            self.assertIn("docs/README.md: expected local guide links", list(check(self.root)))
