"""Exercise a consumer outside the source workspace, using only locked dependencies."""

import json
import os
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from functools import partial
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
STUDIO = ROOT / "examples/studio"


def packages(lock: Path):
    data = tomllib.loads(lock.read_text(encoding="utf-8"))
    return {(p["name"], p["version"], p.get("source"), p.get("checksum")) for p in data["package"]}


def dialogue_matrix(game: Path) -> tuple[list[Path], set[tuple[str, int]]]:
    # Each subset of four actual arrivals, never their Cartesian product.
    files = []
    expected = set()
    for mode in ("first", "menu"):
        for mask in range(16):
            path = game / f"{mode}-{mask}.dialogue.toml"
            files.append(path)
            rows = [
                (a, b)
                for i, (a, b) in enumerate(
                    ((False, False), (False, True), (True, False), (True, True))
                )
                if mask & (1 << i)
            ]
            entrances = ",".join(
                f'{{to="join", set={{a={str(a).lower()}, b={str(b).lower()}}}}}' for a, b in rows
            )
            path.write_text(
                f'''complete = true
entry = "entry"
initial = {{ a=false, b=false }}
[nodes.entry]
mode = "menu"
choices = [{entrances}]
[nodes.join]
mode = "{mode}"
choices = [
  {{to="end", when={{a=true}}}},
  {{to="end", when={{b=true}}}},
  {{to="end"}},
]
[nodes.end]
mode = "menu"
choices = []
''',
                encoding="utf-8",
            )
            if rows:
                possible = (
                    any(a for a, _ in rows),
                    any(b and (mode == "menu" or not a) for a, b in rows),
                    mode == "menu" or (False, False) in rows,
                )
                expected.update(
                    (path.name, line) for line, active in enumerate(possible, 10) if not active
                )
    return files, expected


class StudioTest(unittest.TestCase):
    def build_host(self, tmp: str) -> Path:
        host = Path(tmp) / "host"
        host.mkdir()
        # The target is shared across temporary host roots. Preserve bytes,
        # not old mtimes that let Cargo reuse a different studio-check binary.
        shutil.copytree(STUDIO / "host/src", host / "src", copy_function=shutil.copyfile)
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

    def scan(self, binary: Path, game: Path, *files: Path, hits: int = 0, fresh: bool = False):
        flags = ["--no-cache"] if fresh else []
        run = subprocess.run(
            [binary, "check", "--shadow", "--format", "json", *flags, *(p.name for p in files)],
            cwd=game,
            capture_output=True,
            encoding="utf-8",
            timeout=60,
        )
        self.assertEqual(run.returncode, 0, run.stderr)
        report = json.loads(run.stdout)
        self.assertEqual(report["metrics"]["files_scanned"], len(files))
        self.assertEqual(report["metrics"]["cache_hits"], hits)
        return report["diagnostics"]

    def abilities(self, binary: Path, game: Path) -> None:
        scan = partial(self.scan, binary, game)
        inventory = game / "ember.toml"
        original = inventory.read_bytes()
        # A legal state from another mode must never satisfy an arena ability.
        export = (
            original + b"\n[ember.modes.flight]\nrevision = 7\ncomplete = true\n"
            b"parents = { Dash = { grounded = true } }\n"
            b"states = [{ grounded = true, airborne = true }]\n"
        )
        inventory.write_bytes(export)
        child = game / "aerial.ability.toml"
        source = (STUDIO / "tests" / child.name).read_bytes()
        child.write_bytes(source)
        cold = scan(child)
        self.assertEqual(scan(child, hits=1), cold)
        self.assertEqual(scan(child, fresh=True), cold)
        (hit,) = cold
        self.assertEqual(hit["rule_id"], "ember/impossible-activation")
        self.assertIn("parent excludes 1", hit["message"])

        def excerpt(location):
            span = location["span"]
            return (game / location["path"]).read_bytes()[span["start"] : span["end"]]

        self.assertEqual(excerpt(hit["location"]), b"[{ airborne = true }]")
        parent, mode = [r["location"] for r in hit["related"]]
        self.assertEqual(parent["path"], "ember.toml")
        self.assertEqual(excerpt(parent), b"{ grounded = true }")
        self.assertEqual(parent["span"]["start"], export.index(b"{ grounded = true }"))
        self.assertIn(b"airborne = false", excerpt(mode))

        inventory.write_bytes(export.replace(b"grounded = true", b"grounded = false", 1))
        self.assertEqual(scan(child), [])
        self.assertEqual(scan(child, fresh=True), [])
        inventory.write_bytes(export)
        for quiet in (
            source.replace(b"arena", b"flight"),
            source.replace(b"extend", b"replace"),
            source.replace(b"}]", b"}, { grounded = true }]"),
        ):
            child.write_bytes(quiet)
            self.assertEqual(scan(child), [])

        for invalid, model in (
            (source.replace(b"airborne", b"typo"), export),
            (source.replace(b"Dash", b"Other"), export),
            (source.replace(b"arena", b"other"), export),
            (source.replace(b"{ airborne = true }", b""), export),
            (source.replace(b"{ airborne = true }", b"{}," * 17), export),
            (source, export.replace(b"{ grounded = true }", b"{ typo = true }", 1)),
            (source.replace(b"extend", b"merge"), export),
            (source.replace(b"revision = 7", b"revision = 6"), export),
            (source, export.replace(b"complete = true", b"complete = false", 1)),
            (source, export.replace(excerpt(mode), b"[]", 1)),
            (source, export.replace(b", airborne = false", b"", 1)),
        ):
            child.write_bytes(invalid)
            inventory.write_bytes(model)
            self.assertEqual([d["rule_id"] for d in scan(child)], ["ember/invalid-ability"])

        # All pairs coexist; the triple never does. Test all 8 × 8 requirement subsets.
        def guard(mask: int) -> str:
            return (
                "{ "
                + ", ".join(f"{k} = true" for i, k in enumerate("abc") if mask & (1 << i))
                + " }"
            )

        parents = ", ".join(f"P{i} = {guard(i)}" for i in range(8))
        inventory.write_text(
            "[ember]\nschema = 1\nretired_maps = []\n[ember.modes.arena]\n"
            f"revision = 7\ncomplete = true\nparents = {{ {parents} }}\n"
            "states = [{a=false,b=true,c=true},{a=true,b=false,c=true},{a=true,b=true,c=false}]\n",
            encoding="utf-8",
        )
        files = []
        expected = []
        for a in range(8):
            for b in range(8):
                path = game / f"{a}-{b}.ability.toml"
                path.write_bytes(
                    source.replace(b"Dash", f"P{a}".encode()).replace(
                        b"{ airborne = true }", guard(b).encode()
                    )
                )
                files.append(path)
                if a | b == 7:
                    expected.append((path.name, "ember/impossible-activation"))
        self.assertCountEqual(
            [(d["location"]["path"], d["rule_id"]) for d in scan(*files)], expected
        )
        inventory.write_bytes(original)

    def dialogue(self, binary: Path, game: Path) -> None:
        inventory = game / "ember.toml"
        base = inventory.read_bytes()
        story = game / "gate.dialogue.toml"
        original = (STUDIO / "tests" / story.name).read_bytes()
        story.write_bytes(original)

        scan = partial(self.scan, binary, game)
        metadata = json.loads(
            subprocess.check_output(
                [binary, "explain", "ember/unreachable-choice", "--format", "json"],
                cwd=game,
                timeout=60,
            )
        )
        self.assertEqual(metadata["maturity"], "experimental")
        self.assertFalse(metadata["fixable"])
        cold = scan(story)
        self.assertEqual(scan(story, hits=1), cold)
        self.assertEqual(scan(story, fresh=True), cold)
        self.assertEqual(len(cold), 1)
        finding = cold[0]
        self.assertEqual(finding["rule_id"], "ember/unreachable-choice")
        self.assertIn("earlier branches", finding["message"])
        self.assertEqual(
            [r["location"]["line_col"]["line"] for r in finding["related"]], [17, 18, 3, 9]
        )
        span = finding["location"]["span"]
        self.assertEqual(original[span["start"] : span["end"]], b'{ to = "end" }')
        inventory.write_bytes(base.replace(b"guest = false", b"guest = true"))
        self.assertEqual(scan(story), [])
        self.assertEqual(scan(story, fresh=True), [])
        inventory.write_bytes(base)
        story.write_bytes(original.replace(b'"first"', b'"menu"'))
        self.assertEqual(scan(story), [])

        # A disabled first arm cannot shadow a later fallback.
        disabled = original.replace(b"when = { badge = true }", b'feature = "guest"')
        story.write_bytes(disabled)
        self.assertEqual(scan(story), [])

        for invalid in (
            original.replace(b"complete = true", b"complete = false"),
            original.replace(b'"guest"', b'"unknown"'),
            original.replace(b"badge = true", b"misspelled = true"),
            original.replace(b'"end"', b'"missing"'),
            original.replace(b"initial = {", b"initial = { a=true,b=true,c=true,d=true,e=true,"),
            original + b"external_event = true\n",
            original + b"[nodes.end]\n",
            original + b"#" * 65536,
            b"\xef\xbb\xbf" + original,
            original[:31],
        ):
            story.write_bytes(invalid)
            self.assertEqual([d["rule_id"] for d in scan(story)], ["ember/invalid-dialogue"])

        # A loop can clear the entry flag and restore the response. Removing
        # the entrance makes the loop irrelevant, not its own source of visits.
        loop = b"""complete = true
entry = "entry"
initial = { open = true }
[nodes.entry]
mode = "menu"
choices = [{ to = "room" }]
[nodes.room]
mode = "menu"
choices = [{ to = "end", when = { open = false } }, { to = "loop" }]
[nodes.loop]
mode = "menu"
choices = [{ to = "room", set = { open = false } }]
[nodes.end]
mode = "menu"
choices = []
"""
        story.write_bytes(loop)
        self.assertEqual(scan(story), [])
        story.write_bytes(loop.replace(b', { to = "loop" }', b""))
        blocked = scan(story)
        self.assertEqual(len(blocked), 1)
        self.assertIn("guard false", blocked[0]["message"])
        self.assertEqual(blocked[0]["location"]["line_col"]["line"], 9)
        self.assertEqual([r["location"]["line_col"]["line"] for r in blocked[0]["related"]], [2, 6])
        self.assertEqual(scan(story, fresh=True), blocked)
        # The loop path is the only witness to the end. A new impossible
        # response there exposes that path as related source locations.
        story.write_bytes(
            loop.replace(b"choices = []", b'choices = [{ to = "end", when = { open = true } }]')
        )
        witness = scan(story)
        self.assertEqual(len(witness), 1)
        self.assertEqual(witness[0]["location"]["line_col"]["line"], 15)
        self.assertEqual(
            [r["location"]["line_col"]["line"] for r in witness[0]["related"]], [2, 6, 9, 12, 9]
        )
        story.unlink()

        files, expected = dialogue_matrix(game)
        results = scan(*files)
        self.assertEqual(scan(*files, hits=len(files)), results)
        self.assertEqual(scan(*files, fresh=True), results)
        self.assertTrue(all(d["rule_id"] == "ember/unreachable-choice" for d in results))
        self.assertCountEqual(
            [(d["location"]["path"], d["location"]["line_col"]["line"]) for d in results], expected
        )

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
            self.abilities(binary, game)
            self.dialogue(binary, game)
            shutil.rmtree(game / "studio-rules")
            check(error="missing required YAML rule directory")
