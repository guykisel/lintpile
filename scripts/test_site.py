"""Rule cards should explain their evidence without interpreting arbitrary markup."""

import html
import json
import os
import re
import runpy
import subprocess
import tempfile
import tomllib
import unittest
from html.parser import HTMLParser
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
site = runpy.run_path(str(ROOT / "docs/site/build.py"))
description = site["description"]
rule_card = site["rule_card"]


class Page(HTMLParser):
    """Keep duplicate declarations. Lintpile checks the closed catalogs."""

    def __init__(self):
        super().__init__()
        self.scripts = []
        self.anchors = []
        self.links = []
        self.cards = []

    def handle_starttag(self, tag, attrs):
        fields = dict(attrs)
        if tag == "script":
            self.scripts.append(fields.get("src"))
        anchor = fields.get("id")
        if anchor is not None:
            self.anchors.append({"id": anchor, "tag": tag})
        href = fields.get("href", "")
        if tag == "a" and href.startswith("#"):
            self.links.append({"target": href[1:].partition("?")[0]})
        if tag == "details" and "rule" in fields.get("class", "").split():
            if not anchor or not anchor.startswith("rule-"):
                raise ValueError(f"Expected a rule permalink: {anchor}")
            self.cards.append({"id": anchor.removeprefix("rule-")})


def check_references(binary, root, markup):
    page = Page()
    page.feed(markup)
    page.close()
    if "search.js" not in page.scripts:
        raise ValueError("Page does not load search.js")
    data = {
        "anchors": page.anchors,
        "links": page.links,
        "cards": page.cards,
        "rules": [{"id": rule["id"]} for rule in json.loads((root / "rules.json").read_bytes())],
    }
    (root / "page.json").write_text(
        json.dumps(data, indent=2) + "\n", encoding="utf-8", newline="\n"
    )
    result = subprocess.run(
        [binary, "check", "--format", "json", "--no-cache", "--no-telemetry", "page.json"],
        cwd=root,
        stdout=subprocess.PIPE,
        timeout=30,
        check=True,
    )
    # Generated JSON also attracts unrelated file-size and formatting advice.
    return [
        (d["rule_id"], d["message"])
        for d in json.loads(result.stdout)["diagnostics"]
        if d["rule_id"].startswith("identifiers/")
    ]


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
            rule_card(rule, {}, methods, "abc")
        sources = {"demo/test": ("source.rs#L12", "walk")}
        card = rule_card(rule, sources, methods, "abc")
        self.assertIn('data-category="style"', card)
        (tags,) = re.findall(r'data-tags="([^"]+)"', card)
        self.assertEqual(json.loads(html.unescape(tags)), rule["tags"])
        self.assertIn('href="source.rs#L12"', card)
        self.assertIn('href="#tech-walk">Parent chain traversal</a>', card)
        self.assertIn("Test <code>input</code>", card)
        self.assertEqual(rule["description"], "Test `input`")

        self.assertNotIn("#fix-preview", card)
        self.assertNotIn("Rule guide", card)
        rule["fixable"] = True
        prefix = site["REPO"] + "/blob/main/docs/"
        rule["docs_url"] = prefix + "game-dsls.md#gamemaker"
        card = rule_card(rule, sources, methods, "abc")
        self.assertIn('href="#fix-preview"', card)
        self.assertIn('/blob/abc/docs/game-dsls.md#gamemaker"', card)
        for url in [None, "javascript:void(0)", prefix + "../README.md", prefix + 'a.md#x"']:
            with self.subTest(url=url):
                self.assertEqual(site["guidance"](url, "abc"), "")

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
            self.check_navigation(binary, Path(tmp), page)
            examples = tomllib.loads((ROOT / "docs/site/examples.toml").read_text(encoding="utf-8"))
            for rule_id, example in examples.items():
                with self.subTest(rule=rule_id):
                    card = page.split(f'id="rule-{rule_id}"', 1)[1].split("</details>", 1)[0]
                    snippets = re.findall(r"<pre>(.*?)</pre>", card, re.DOTALL)
                    self.assertEqual(
                        [html.unescape(s) for s in snippets],
                        [example[key] for key in ("config", "before", "after")],
                    )
                    self.check_example(binary, rule_id, example)
            commands = (ROOT / "docs/site/commands.txt").read_text(encoding="utf-8").splitlines()
            self.assertEqual(
                re.findall(r'<details id="cmd-([^"]+)">', page),
                [path.replace(" ", "/") for path in commands],
            )

    def check_navigation(self, binary, root, page):
        (root / "lintpile.toml").write_bytes((ROOT / "scripts/site-references.toml").read_bytes())
        self.assertEqual(check_references(binary, root, page), [])
        subprocess.run(
            ["node", "--test", ROOT / "scripts/site-navigation.test.mjs"],
            cwd=root,
            check=True,
            timeout=30,
        )

        # Drop just the card designation, leaving the anchor and links intact.
        missing = page.replace('class="rule"', 'class="other"', 1)
        self.assertEqual(
            [rule for rule, _ in check_references(binary, root, missing)], ["identifiers/unknown"]
        )
        for broken, expected in [
            ('<a href="#missing-anchor">test</a>', "identifiers/unknown"),
            ('<div id="rules"></div>', "identifiers/incomplete"),
            ('<details class="rule" id="rule-demo/unknown"></details>', "identifiers/unknown"),
        ]:
            with self.subTest(broken=broken):
                findings = check_references(binary, root, page + broken)
                self.assertEqual([rule for rule, _ in findings], [expected], findings)

    def check_example(self, binary, rule_id, example):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            name = example["file"]
            self.assertRegex(name, r"^[a-zA-Z0-9_.-]+\.(asmdef|cpp)$")
            (root / "lintpile.toml").write_bytes((example["config"] + "\n").encode())
            for case, expected in [("before", [(rule_id, name)]), ("after", [])]:
                (root / name).write_bytes((example[case] + "\n").encode())
                result = subprocess.run(
                    [binary, "check", "--format", "json", "--no-cache", "--no-telemetry"],
                    cwd=root,
                    stdout=subprocess.PIPE,
                    timeout=30,
                )
                self.assertIn(result.returncode, (0, 1))
                findings = json.loads(result.stdout)["diagnostics"]
                self.assertEqual(
                    [(d["rule_id"], d["location"]["path"]) for d in findings], expected
                )
