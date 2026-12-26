"""Rule cards should explain their evidence without interpreting arbitrary markup."""

import runpy
import unittest
from pathlib import Path

site = runpy.run_path(str(Path(__file__).resolve().parents[1] / "docs/site/build.py"))
description = site["description"]
rule_card = site["rule_card"]


class RuleCardTests(unittest.TestCase):
    def test_code_spans_escape_both_inline_code_and_prose(self):
        self.assertEqual(
            description('Use `std::fs` & `Vec<T>` <img src="x">'),
            "Use <code>std::fs</code> &amp; <code>Vec&lt;T&gt;</code> &lt;img src=&quot;x&quot;&gt;",
        )
        for text in ["`unclosed", "``literal``", "`one\ntwo`", "plain text"]:
            self.assertEqual(description(text), text)

    def test_source_and_technique_are_resolved_by_id_not_topic(self):
        rule = dict(
            id="demo/test",
            linter="demo",
            tags=["graph"],
            category="style",
            default_severity="warning",
            confidence="high",
            name="Demo",
            fixable=False,
            description="Test `input`",
        )
        methods = {"walk": {"name": "Parent chain traversal"}}
        with self.assertRaisesRegex(ValueError, "Missing rule source"):
            rule_card(rule, {}, methods)
        card = rule_card(rule, {"demo/test": ("source.rs#L12", "walk")}, methods)
        self.assertIn('href="source.rs#L12"', card)
        self.assertIn('href="#tech-walk">Parent chain traversal</a>', card)
        self.assertIn("Test <code>input</code>", card)
        self.assertEqual(rule["description"], "Test `input`")
