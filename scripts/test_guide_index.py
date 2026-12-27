"""Check the task index's local guide links, not arbitrary Markdown or external URLs."""

import re
import unittest
from pathlib import Path

DOCS = Path(__file__).resolve().parents[1] / "docs"


class GuideIndexTests(unittest.TestCase):
    def test_local_guides_and_plain_section_headings(self):
        readme = (DOCS.parent / "README.md").read_text(encoding="utf-8")
        self.assertIn("](docs/README.md)", readme)
        index = (DOCS / "README.md").read_text(encoding="utf-8")
        # Compare spellings even on case-insensitive filesystems. Never open a path
        # supplied by the index: only the Markdown guides in this directory.
        guides = {p.name: p for p in DOCS.glob("*.md") if p.is_file() and not p.is_symlink()}
        links = re.findall(r"\]\(([^()\n]+)\)", index)
        self.assertTrue(links)
        self.assertEqual(len(links), index.count("]("), "Use simple inline links in docs/README.md")
        for link in links:
            with self.subTest(link=link):
                name, fragment, section = link.partition("#")
                self.assertTrue(name in guides, f"No local guide named {name!r}")
                if fragment:
                    text = guides[name].read_text(encoding="utf-8")
                    headings = re.findall(r"^## ([A-Za-z0-9 -]+)$", text, re.MULTILINE)
                    self.assertIn(section, [h.lower().replace(" ", "-") for h in headings])
