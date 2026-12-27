"""Exercise a consumer outside the source workspace, using only locked dependencies."""

import json
import os
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
STUDIO = ROOT / "examples/studio"


def packages(lock: Path):
    data = tomllib.loads(lock.read_text(encoding="utf-8"))
    return {(p["name"], p["version"], p.get("source"), p.get("checksum")) for p in data["package"]}


class StudioTest(unittest.TestCase):
    def build_host(self, tmp: str) -> Path:
        host = Path(tmp) / "host"
        host.mkdir()
        shutil.copytree(STUDIO / "host/src", host / "src")
        manifest = (STUDIO / "host/Cargo.toml").read_text(encoding="utf-8")
        crates = json.dumps((ROOT / "crates").as_posix(), ensure_ascii=False)[1:-1]
        (host / "Cargo.toml").write_text(
            manifest.replace("../../../crates", crates), encoding="utf-8"
        )

        # Seed resolution, then reject drift before compiling any dependency.
        lock = host / "Cargo.lock"
        shutil.copyfile(ROOT / "Cargo.lock", lock)
        subprocess.run(
            ["cargo", "tree", "--offline", "--depth", "0"], cwd=host, check=True, timeout=60
        )
        self.assertEqual(
            packages(lock) - packages(ROOT / "Cargo.lock"), {("studio-check", "0.1.0", None, None)}
        )
        target = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
        subprocess.run(
            ["cargo", "build", "--frozen", "--target-dir", target],
            cwd=host,
            check=True,
            timeout=480,
        )
        return target / "debug" / ("studio-check.exe" if os.name == "nt" else "studio-check")

    def test_downstream(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = self.build_host(tmp)
            game = Path(tmp) / "game"
            game.mkdir()
            shutil.copytree(STUDIO / "studio-rules", game / "studio-rules")
            shutil.copyfile(STUDIO / "tests/cook.py", game / "cook.py")
            config = (
                (STUDIO / "lintpile.toml")
                .read_text(encoding="utf-8")
                .replace("[workspace]", '[workspace]\ncache_dir = ".cache"')
            )
            settings = game / "lintpile.toml"
            settings.write_text(config, encoding="utf-8")
            inventory = game / "ember.toml"
            export = (STUDIO / "ember.toml").read_text(encoding="utf-8")
            inventory.write_text(export, encoding="utf-8")
            (game / "boot.startmap").write_bytes(b"Harbor\r\n")
            (game / "other.startmap").write_bytes(b"HarborEast\n")
            paths = ["boot.startmap", "other.startmap", "cook.py"]

            def check(*flags: str, hits: int = 0, error: str = ""):
                run = subprocess.run(
                    [binary, "check", "--format", "json", *flags, *paths],
                    cwd=game,
                    capture_output=True,
                    encoding="utf-8",
                    timeout=60,
                )
                self.assertEqual(run.returncode, 2 if error else 1, run.stderr + run.stdout)
                if error:
                    self.assertIn(error, run.stderr)
                    return []
                report = json.loads(run.stdout)
                self.assertEqual(report["metrics"]["files_scanned"], len(paths))
                self.assertEqual(report["metrics"]["cache_hits"], hits)
                return report["diagnostics"]

            cold = check()
            self.assertEqual(
                [
                    (d["linter"], d["rule_id"], d["location"]["path"], d["location"]["span"])
                    for d in cold
                ],
                [
                    ("ember", "ember/retired-map", "boot.startmap", {"start": 0, "end": 6}),
                    ("yaml", "studio/explicit-cook-target", "cook.py", {"start": 65, "end": 78}),
                ],
            )
            self.assertEqual(check(hits=3), cold)
            rule = game / "studio-rules/cook.yaml"
            original = rule.read_bytes()
            rule.write_bytes(original.replace(b"cook_assets", b"cook_levels"))
            self.assertEqual(check(), cold[:1])
            self.assertEqual(check("--no-cache"), cold[:1])
            rule.write_bytes(original)
            self.assertEqual(check(), cold)
            inventory.write_text(export.replace("Harbor", "Forest"), encoding="utf-8")
            changed = check()
            self.assertEqual(changed, cold[1:])
            self.assertEqual(changed, check("--no-cache"))
            inventory.write_text(export.replace("schema = 1", "schema = 2"), encoding="utf-8")
            check(error="inventory schema 1")
            inventory.write_text(export + "typo = true\n", encoding="utf-8")
            check(error="unknown field")
            inventory.write_text(export.replace("Harbor", ""), encoding="utf-8")
            check(error="nonempty")
            inventory.write_text(export, encoding="utf-8")
            settings.write_text(config.replace('ember = "2"', 'ember = "3"'), encoding="utf-8")
            check(error="Ember target 2")
            settings.write_text(config, encoding="utf-8")

            # Rehearse promoting one local rule using a real, already embedded definition.
            source = ROOT / "crates/lintpile-smells/src/patterns/python-smells.yaml"
            overlay = game / "studio-rules/python.yaml"
            overlay.write_bytes(source.read_bytes())
            paths.append("tool.py")
            (game / "tool.py").write_bytes(b"breakpoint()\nother_breakpoint()\n")
            settings.write_text(
                config.replace("use_builtins = true", "use_builtins = false"), encoding="utf-8"
            )
            local = check()
            self.assertEqual(local[:2], cold)
            self.assertEqual([d["rule_id"] for d in local[2:]], ["smells/python-breakpoint"])
            overlay.unlink()
            settings.write_text(config, encoding="utf-8")
            self.assertEqual(check(), local)
            stock = subprocess.run(
                [
                    "cargo",
                    "run",
                    "--frozen",
                    "-q",
                    "-p",
                    "lintpile-cli",
                    "--",
                    "--config",
                    settings,
                    "check",
                    "--no-cache",
                    "--format",
                    "json",
                    game / "cook.py",
                    game / "tool.py",
                ],
                cwd=ROOT,
                capture_output=True,
                encoding="utf-8",
                timeout=300,
            )
            self.assertEqual(stock.returncode, 1, stock.stderr)
            self.assertEqual(json.loads(stock.stdout)["diagnostics"], local[1:])
            shutil.rmtree(game / "studio-rules")
            check(error="missing required YAML rule directory")
