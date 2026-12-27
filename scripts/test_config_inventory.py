import io
import json
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

import config_inventory as inv

OID = "a" * 40
CANARY = "UNTRUSTED_SENTINEL"


class Response(io.BytesIO):
    status = 200


def listing(*paths):
    tree = [{"mode": "100644", "path": p, "sha": OID} for p in paths]
    tree.extend({"mode": mode, "path": "Makefile"} for mode in ["120000", "160000", "040000"])
    return Response(json.dumps({"sha": OID, "tree": tree, "truncated": False}).encode())


class TestInventory(unittest.TestCase):
    def setUp(self):
        d = TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.cache = Path(d.name)
        self.pins = [("a/b", OID), ("c/d", OID)]

    @patch("config_inventory.http.client.HTTPSConnection")
    def test_offline_holdout(self, connection):
        frame = self.cache / "frame.json"
        rows = [{"repo": repo, "rev": rev} for repo, rev in self.pins]
        frame.write_text(json.dumps(rows), encoding="utf8")
        ids = []
        for offset in (0, 1):
            args = [
                "inventory",
                str(frame),
                str(self.cache),
                "--seed",
                "trial",
                "--limit",
                "1",
                "--offset",
                str(offset),
            ]
            with patch("sys.argv", args), patch("sys.stdout", new_callable=io.StringIO) as stdout:
                self.assertEqual(inv.main(), 1)
            report = json.loads(stdout.getvalue())
            self.assertEqual(report["coverage"], {"uncached": 1})
            ids.append(report["records"][0]["id"])
        self.assertNotEqual(ids[0], ids[1])
        connection.assert_not_called()

    @patch("config_inventory.http.client.HTTPSConnection")
    def test_no_matches_and_network_error_are_distinct(self, connection):
        connection.return_value.getresponse.side_effect = [
            listing("not-a-config"),
            TimeoutError(CANARY),
        ]
        report = inv.survey(self.pins, self.cache, 2)
        self.assertEqual(report["coverage"], {"complete": 1, "stopped": 1})
        self.assertEqual(report["records"][0]["counts"], {})
        self.assertNotIn("counts", report["records"][1])
        self.assertNotIn(CANARY, json.dumps(report))

    def test_hook_roles(self):
        self.assertEqual(inv.classify(".pre-commit-hooks.yaml"), "root:hook_manifest")
        self.assertEqual(inv.classify("tools/.pre-commit-config.yaml"), "nested:precommit")
        self.assertEqual(inv.classify("examples/.pre-commit-hooks.yaml"), "secondary:hook_manifest")
        self.assertIsNone(inv.classify(".pre-commit-hooks.yaml.bak"))

    def test_sample(self):
        a = {"repo": "A/B", "rev": OID, "family": "shared"}
        rows = [a, {**a, "repo": "f/g"}, {"repo": "c/d", "rev": OID}, a]
        result = inv.select(rows, "seed")
        self.assertCountEqual(result, self.pins)
        self.assertEqual(inv.select(list(reversed(rows)), "seed"), result)
        for case, bad in [
            ("unpinned revision", {"rev": "main"}),
            ("parent segment", {"repo": "a/.."}),
            ("query", {"repo": "a/b?x"}),
            ("extra segment", {"repo": "a/b/c"}),
            ("conflicting revision", {"rev": "b" * 40}),
            ("unexpected field", {"url": "bad"}),
        ]:
            with self.subTest(case=case), self.assertRaises(ValueError):
                inv.select([a, {**a, **bad}], "seed")

    @patch("config_inventory.http.client.HTTPSConnection")
    def test_recursive_and_replay(self, connection):
        conn = connection.return_value
        conn.getresponse.return_value = listing(
            "Makefile",
            "app/Makefile",
            "games/lib/package.json",
            "app/package.json",
            "tests/sub/.gitignore",
            "docs/CODEOWNERS",
            "other/CODEOWNERS",
            ".github/workflows/test.yml",
            "app/.github/workflows/no.yml",
            CANARY + "/clippy.toml",
            CANARY + "\nMakefile",
        )
        first = inv.survey(self.pins, self.cache, 1)
        self.assertEqual(first["coverage"], {"complete": 1, "uncached": 1})
        self.assertEqual(first["extra_family_below_root"], 1)
        self.assertEqual(
            first["repositories"],
            {
                "root:make": 1,
                "nested:make": 1,
                "nested:npm": 1,
                "secondary:ignore": 1,
                "provider:owners": 1,
                "provider:actions": 1,
                "nested:clippy": 1,
            },
        )
        self.assertEqual(first["records"][0]["counts"]["nested:npm"], 2)
        self.assertEqual(first, inv.survey(self.pins, self.cache, 0))
        conn.request.assert_called_once_with(
            "GET",
            f"/repos/a/b/git/trees/{OID}?recursive=1",
            headers={"User-Agent": "lintpile-config-inventory"},
        )
        self.assertNotIn(CANARY, json.dumps(first))
        (cached,) = self.cache.iterdir()
        self.assertNotIn(CANARY, cached.read_text(encoding="utf8"))
        contents = json.loads(cached.read_text(encoding="utf8"))
        contents["matches"] = [[CANARY + ":npm", OID]]
        cached.write_text(json.dumps(contents), encoding="utf8")
        bad = inv.survey(self.pins, self.cache, 0)
        self.assertEqual(bad["coverage"]["invalid"], 1)
        self.assertNotIn(CANARY, json.dumps(bad))

    @patch("config_inventory.http.client.HTTPSConnection")
    def test_incomplete_never_clean(self, connection):
        conn = connection.return_value
        for status, body, reason in [
            (404, b"", "not_found"),
            (200, b'{"truncated":true}', "truncated"),
            (200, b'{"a":1,"a":2}', "invalid"),
            (200, CANARY.encode(), "invalid"),
            (200, b"x" * 500, "oversized"),
        ]:
            response = Response(body)
            response.status = status
            conn.getresponse.return_value = response
            with patch.object(inv, "MAX_BYTES", 400):
                report = inv.survey(self.pins[:1], self.cache, 1)
            self.assertEqual(report["coverage"], {reason: 1})
            self.assertNotIn(CANARY, json.dumps(report))
        self.assertFalse(list(self.cache.iterdir()))

    @patch("config_inventory.http.client.HTTPSConnection")
    def test_stop_on_redirect_or_backoff(self, connection):
        for code in [301, 403, 429]:
            response = Response(CANARY.encode())
            response.status = code
            connection.return_value.getresponse.return_value = response
            report = inv.survey(self.pins, self.cache, 2)
            self.assertEqual(report["coverage"], {"stopped": 1, "uncached": 1})
            self.assertNotIn(CANARY, json.dumps(report))
