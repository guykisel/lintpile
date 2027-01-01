"""Rule cards should explain their evidence without interpreting arbitrary markup."""

import html
import json
import os
import re
import runpy
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
site = runpy.run_path(str(ROOT / "docs/site/build.py"))
description = site["description"]
rule_card = site["rule_card"]


class CommandTests(unittest.TestCase):
    def test_inventory_belongs_to_the_documented_checkout(self):
        with tempfile.TemporaryDirectory() as tmp:
            checkout = Path(tmp)
            inventory = checkout / "docs/site/commands.txt"
            inventory.parent.mkdir(parents=True)
            inventory.write_text("check\nx\nscan2\nscan2 asset_sync\n", encoding="utf-8")
            self.assertEqual(
                site["command_paths"](checkout, self.fail),
                ["check", "x", "scan2", "scan2 asset_sync"],
            )
            for bad in ["check", "help", "scan2 --version", "../other"]:
                with self.subTest(bad=bad), self.assertRaises(ValueError):
                    inventory.write_text(f"check\n{bad}\n", encoding="utf-8")
                    site["command_paths"](checkout, self.fail)

    def test_nested_help_uses_separate_arguments(self):
        def cli(*args):
            self.assertEqual(args, ("scan2", "asset_sync", "--help"))
            return "Read <assets>"

        card = site["command_card"]("scan2 asset_sync", cli)
        self.assertIn('id="cmd-scan2/asset_sync"', card)
        self.assertIn("lintpile scan2 asset_sync", card)
        self.assertIn("Read &lt;assets&gt;", card)

    def test_legacy_checkout_uses_its_own_help(self):
        def cli(*args):
            self.assertEqual(args, ("--help",))
            return "Commands:\n  check  Scan\n  x  Short\n  scan2  New\n  help  Print help"

        with tempfile.TemporaryDirectory() as tmp:
            self.assertEqual(site["command_paths"](Path(tmp), cli), ["check", "x", "scan2"])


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
            tags=["graph", 'a & "b"'],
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
        self.assertIn('data-category="style"', card)
        (tags,) = re.findall(r'data-tags="([^"]+)"', card)
        self.assertEqual(json.loads(html.unescape(tags)), rule["tags"])
        self.assertIn('href="source.rs#L12"', card)
        self.assertIn('href="#tech-walk">Parent chain traversal</a>', card)
        self.assertIn("Test <code>input</code>", card)
        self.assertEqual(rule["description"], "Test `input`")

    def test_default_cli_preview_links_registered_rules_to_committed_sources(self):
        # Refresh the default binary even if a reduced build ran most recently.
        subprocess.run(
            ["cargo", "build", "--locked", "--offline", "-q", "-p", "lintpile-cli"],
            cwd=ROOT,
            check=True,
            timeout=300,
        )
        target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
        binary = target / "debug" / ("lintpile.exe" if os.name == "nt" else "lintpile")
        with tempfile.TemporaryDirectory() as tmp:
            site["build"](binary, "preview", Path(tmp), ROOT)
            page = (Path(tmp) / "index.html").read_text(encoding="utf-8")
            commands = (ROOT / "docs/site/commands.txt").read_text(encoding="utf-8").splitlines()
            self.assertEqual(
                re.findall(r'<details id="cmd-([^"]+)">', page),
                [path.replace(" ", "/") for path in commands],
            )
