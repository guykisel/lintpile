"""Exercise the comparison gates independently of scanner behavior and timing."""

import json
import sys
import tempfile
import unittest
from pathlib import Path
from subprocess import CompletedProcess
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "experiments"))
import rule_quality as quality


def report(files, findings, status=None):
    return CompletedProcess(
        [],
        0,
        json.dumps(
            {
                "schema_version": "lintpile.agent.v2",
                "summary": {
                    "files_scanned": files,
                    "status": status or ("violations" if findings else "clean"),
                },
                "findings": findings,
            }
        ),
        "",
    )


class RuleQuality(unittest.TestCase):
    def setUp(self):
        self.enterContext(patch.object(quality, "print", create=True))

    def test_loader_requires_the_intended_call_and_complete_negatives(self):
        def hits(end, file="asset.cpp"):
            return report(
                1,
                [
                    {"rule_id": rule, "file": file, "line": 1, "span": {"start": 13, "end": end}}
                    for rule in ("probe/game-path", "unreal/cpp-hardcoded-game-path")
                ],
            )

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "rules").mkdir()
            for second, status, reason in (
                (hits(60), "clean", None),
                (hits(60), "incomplete", "incomplete"),
                (hits(59), "clean", "Loader mismatch in case 1"),
                (hits(60, "decoy.cpp"), "clean", "Loader mismatch in case 1"),
            ):
                runs = [hits(59), second, report(1, [], status), report(1, [])]
                with (
                    self.subTest(second=second.stdout, status=status),
                    patch.object(quality, "invoke", side_effect=runs),
                ):
                    if reason:
                        with self.assertRaisesRegex(ValueError, reason):
                            quality.loader(root)
                    else:
                        quality.loader(root)

    def test_matching_trigger_variants_cannot_share_a_decoy(self):
        def scan(root, flag, output, *args, **kwargs):
            count = 20 if output.name == "unfiltered.json" else 1
            events: list[dict[str, object]] = [{"ph": "B", "name": "lintpile::yaml_scan"}] * count
            hits = []
            for name in ("dbg", "todo"):
                rule = f"smells/rust-{name}-macro"
                events.extend([{"ph": "B", "args": {"rule": rule}}] * count)
                hits.append({"rule_id": rule, "file": file, "line": 1})
            output.write_text(json.dumps(events), encoding="utf-8")
            return report(20, hits)

        for file in ("sources/source0.rs", "sources/source1.rs"):
            with tempfile.TemporaryDirectory() as tmp, patch.object(quality, "invoke", scan):
                root = Path(tmp)
                (root / "rules/ai-smells").mkdir(parents=True)
                quality.write(
                    root / "rules/ai-smells/rust-smells.yaml",
                    '  triggers: ["dbg"]\n  triggers: ["todo"]\n',
                )
                if file == "sources/source0.rs":
                    quality.trigger_cost(root)
                else:
                    with self.assertRaisesRegex(ValueError, "source1.rs"):
                        quality.trigger_cost(root)

    def test_release_comparison_requires_same_work_and_sentinel(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "source"
            (source / "crates").mkdir(parents=True)
            (source / "crates/quiet.rs").write_bytes(b"fn quiet() {}")

            def scan(root, *args, **kwargs):
                quiet = root / "crates/quiet.rs"
                if case == "rename" and quiet.exists():
                    quiet.rename(quiet.with_name("changed.rs"))
                if case == "edit":
                    quiet.write_bytes(b"fn other() {}")
                path = "crates/quiet.rs" if case == "decoy" else "crates/sentinel.rs"
                hits = [
                    {"file": path, "line": 1, "rule_id": f"smells/rust-{name}-macro"}
                    for name in ("dbg", "todo")
                ]
                return report(
                    1 if case == "skip" else 2, hits, "incomplete" if case == "partial" else None
                )

            for case, reason in (
                ("normal", None),
                ("partial", "incomplete"),
                ("skip", "files"),
                ("decoy", "sentinel"),
                ("rename", "inputs"),
                ("edit", "inputs"),
            ):
                root = Path(tmp) / case
                (root / "rules/ai-smells").mkdir(parents=True)
                quality.write(
                    root / "rules/ai-smells/rust-smells.yaml",
                    '  triggers: ["dbg"]\n  triggers: ["todo"]\n',
                )
                with (
                    self.subTest(case=case),
                    patch.object(quality, "ROOT", source),
                    patch.object(quality, "invoke", scan),
                ):
                    if reason:
                        with self.assertRaisesRegex(ValueError, reason):
                            quality.release_comparison(root)
                    else:
                        quality.release_comparison(root)
