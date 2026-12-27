"""Small rule-authoring experiments. Only writes inside a temporary project."""

import argparse
import hashlib
import json
import os
import shutil
import statistics
import subprocess
import tempfile
import time
from collections import Counter
from pathlib import Path

from reduce_fixture import reduce_fixture

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / os.environ.get("CARGO_TARGET_DIR", "target")
EXE = "lintpile.exe" if os.name == "nt" else "lintpile"


def invoke(root, *args, trace=False):
    env = dict(os.environ)
    if trace:
        env["LINTPILE_LOG"] = "warn,lintpile_smells=debug"
    run = subprocess.run(
        [CLI, *args],
        cwd=root,
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        timeout=30,
    )
    if run.returncode not in (0, 1):
        raise RuntimeError((args, run.returncode, run.stderr, run.stdout))
    return run


def findings(root, path, trace=None):
    flags = ["--trace-perf", trace] if trace else []
    run = invoke(root, *flags, "check", path, "--no-cache", "--format", "agent", trace=bool(trace))
    return json.loads(run.stdout)["findings"]


def write(path, text):
    path.write_text(text, encoding="utf-8", newline="\n")


def expression_layout(root):
    # Keep positives isolated so an unrelated example cannot supply a trigger.
    path = Path("crates/lintpile-smells/src/probe.rs")
    (root / path).parent.mkdir(parents=True, exist_ok=True)
    for gap in ("", " ", "\t", "\n", "\r\n", " /* gap */ "):
        direct = f'expr.text{gap}(){gap}.split_once{gap}("===")'
        loop = f"text.split_once{gap}(op)"
        prefix = f'let text = expr.text{gap}(); for op in ["==", "==="]'
        for source, expected in (
            (f"let _ = {direct};", direct),
            (f"{prefix} {{ let _ = {loop}; }}", loop),
            (f"{prefix} {{ let _ = other.split_once{gap}(op); }}", None),
            (f'let _ = r#"{direct}"#;', None),
        ):
            text = f"fn inspect() {{ /* é */ {source} }}\n"
            write(root / path, text)
            result = invoke(root, "check", path, "--no-cache", "--format", "json")
            report = json.loads(result.stdout)
            if report["metrics"]["files_scanned"] != 1:
                raise ValueError("Layout control did not scan one file")
            spans = [
                hit["location"]["span"]
                for hit in report["diagnostics"]
                if hit["rule_id"] == "project/expression-text-split"
            ]
            wanted = []
            if expected:
                start = text.encode().index(expected.encode())
                wanted.append({"start": start, "end": start + len(expected.encode())})
            if spans != wanted:
                raise ValueError((source, spans, wanted))
    print("Expression split: 24 layout and byte-span controls passed")


def boundary_checks(root):
    """Change one source of evidence while a second finding remains live."""
    root.mkdir()
    state = "state-keys/possible-typo"
    assertion = "unreal/cpp-check-side-effect"

    def location(path, text, token, *, last=False):
        data = text.encode()
        start = (data.rindex if last else data.index)(token.encode())
        return path, start, start + len(token.encode())

    def actual(loc):
        return loc["path"], loc["span"]["start"], loc["span"]["end"]

    def check(label, rule, expected):
        for mode, flags in [("uncached", ("--no-cache",)), ("reuse", ()), ("warm", ())]:
            run = invoke(root, "check", "--shadow", "--format", "json", *flags)
            report = json.loads(run.stdout)
            metrics = report["metrics"]
            if mode == "warm" and metrics["cache_hits"] != metrics["files_scanned"]:
                raise ValueError(label, "incomplete warm scan", metrics["cache_hits"])
            observed = Counter(
                (actual(d["location"]), tuple(actual(r["location"]) for r in d.get("related", [])))
                for d in report["diagnostics"]
                if d["rule_id"] == rule
            )
            if run.returncode or observed != Counter(expected):
                raise ValueError(label, mode, expected, observed)

    key = "harbour_repaired"
    readers = f"/* café */ quest.get('{key}'); badges.get('{key}');\n"
    writers = "quest.set('harbor_repaired')\nbadges.set('harbour_repiared')\n"
    write(root / "read.js", readers)
    write(root / "write.py", writers)
    quest = location("read.js", readers, key), (location("write.py", writers, "harbor_repaired"),)
    badge = (
        location("read.js", readers, key, last=True),
        (location("write.py", writers, "harbour_repiared"),),
    )
    policy = '[workspace]\nvcs="none"\n[targets]\nunreal="5.5"\n'
    sources = ["read.js", "write.py", "extra.py"]
    for order in [sources, sources[::-1]]:
        config = policy + "".join(
            f"[linters.state_keys.{name}]\nsources={json.dumps(order)}\n"
            f'readers=["{name}.get"]\nwriters=["{name}.set"]\n'
            for name in ["quest", "badges"]
        )
        write(root / "lintpile.toml", config)
        for extra, expected in [
            ("", [quest, badge]),
            ("quest.set(name)", [badge]),
            ("quest.set('harbour_repiared')", [badge]),
            ("badges.set('harbour_repaired')", [quest]),
            ("other.quest.set(name)", [quest, badge]),
            ("", [quest, badge]),
        ]:
            write(root / "extra.py", extra + "\n")
            check((order, extra), state, expected)

    # Swap a live condition and a deferred body. Same tokens, same count, different span.
    live = "check(++Count);"
    deferred = "check(Queue([&] { return ++Count; }));"
    for first, second in [(live, deferred), (deferred, live)]:
        code = f"void f(int& Count, int& Other) {{ {first} {second} check(++Other); }}\n"
        write(root / "test.cpp", code)
        count = location("test.cpp", code, "++Count", last=second == live)
        other = location("test.cpp", code, "++Other")
        check(first, assertion, [(count, ()), (other, ())])
    print("Evidence boundaries: state namespaces, writer order and deferred callbacks passed")


def comment_reduction(root):
    # The ok directive is itself a comment. It must not create the disagreement
    # or stand in for the preceding comment that actually distinguishes the rules.
    root.mkdir()
    base = root / "any.yaml"
    other = root / "approved.yaml"
    body = """id: probe/log
language: TypeScript
severity: warning
message: Unapproved log
rule:
  kind: expression_statement
  regex: '^console[.]log'
  not:
    follows:
      kind: comment
"""
    write(base, body)
    write(other, body + "      regex: 'approved'\n")
    source = root / "case.ts"
    output = root / "out/case.ts"
    output.parent.mkdir()
    call = "console.log(1);\n"

    def replay(prefix):
        write(source, prefix + call)
        return reduce_fixture(
            source, 1 + prefix.count("\n"), "probe/log", "ok", (CLI, base), (CLI, other), output
        )

    for prefix, reason in [
        ("", "Seed does not distinguish"),
        ("// approved\n", "Seed does not distinguish"),
        ("// \0\n", "Incomplete unannotated source scan"),
    ]:
        try:
            replay(prefix)
        except ValueError as error:
            if not str(error).startswith(reason) or output.exists():
                raise
        else:
            raise ValueError("The assertion created a disagreement on agreeing inputs")
    removed = replay("other();\n// unrelated\n")
    if removed != 1 or output.read_bytes() != f"// unrelated\n// ok: probe/log\n{call}".encode():
        raise ValueError("Lost the comment needed on the unannotated line")
    print("Comment reduction: agreeing seeds rejected, distinguishing comment preserved")


def reduction(root):
    rule = "smells/ts-console-log"
    original = root / "rules/ai-smells/ts-smells.yaml"
    body = original.read_text(encoding="utf-8")
    start = body.index("\n  not:", body.index(f"id: {rule}\n"))
    mutant = root / "unguarded.yaml"
    write(mutant, body[:start] + body[body.index("\nlintpile:", start) :])
    guarded, unguarded = (CLI, original), (CLI, mutant)
    source = root / "case.ts"
    output = root / "out/case.ts"
    output.parent.mkdir()
    binding = b"const console = local;\r\n"
    call = b"console.log(1);\r\n"
    source.write_bytes(b"other();\r\n" + binding + call + b"other();\r\n")
    for assertion, left, right in [("ok", guarded, unguarded), ("ruleid", unguarded, guarded)]:
        removed = reduce_fixture(source, 3, rule, assertion, left, right, output)
        expected = binding + f"// {assertion}: {rule}\r\n".encode() + call
        if removed != 2 or output.read_bytes() != expected:
            raise ValueError("Did not preserve the distinguishing shadow declaration and call")
        output.unlink()

    # A zero budget still replays, but must not trim or replace an existing file.
    if reduce_fixture(source, 3, rule, "ok", guarded, unguarded, output, budget=0):
        raise ValueError("Exceeded the deletion budget")
    try:
        reduce_fixture(source, 3, rule, "ok", guarded, unguarded, output)
    except FileExistsError:
        if (
            output.read_bytes()
            != b"other();\r\n"
            + binding
            + b"// ok: smells/ts-console-log\r\n"
            + call
            + b"other();\r\n"
        ):
            raise ValueError("Changed an existing output") from None
        output.unlink()
    else:
        raise ValueError("Replaced an existing output")

    # Both versions flag a global call. An unregistered rule is not a quiet result.
    source.write_bytes(call)
    for name, reason in [
        (rule, "Seed does not distinguish"),
        ("probe/absent", "Unexpected test-rules"),
    ]:
        try:
            reduce_fixture(source, 1, name, "ok", guarded, unguarded, output)
        except ValueError as error:
            if not str(error).startswith(reason) or output.exists():
                raise
        else:
            raise ValueError("Accepted agreement or an unregistered rule")
    print("Fixture reduction: shadow guard, both directions and refusal controls passed")


def mutations(root):
    suite = invoke(root, "test-rules", "rules")
    if suite.returncode or ", 0 assertion(s)," in suite.stdout:
        raise RuntimeError((suite.stdout, suite.stderr))
    print("Baseline", suite.stdout.strip())
    cases = [
        (
            "python",
            "pattern: $DICT[$KEY]",
            "pattern: $DICT[$OTHER]",
            "py",
            "if key in data:\n    use(data[other])\n",
            "smells/python-lbyl-dict-lookup",
        ),
        (
            "csharp",
            "pattern: $DICT[$KEY]",
            "pattern: $DICT[$OTHER]",
            "cs",
            "class C { void F(){ if (d.ContainsKey(k)) { Use(d[j]); } } }\n",
            "smells/csharp-lbyl-contains-key",
        ),
        (
            "python",
            "pattern: assert $X == $X",
            "pattern: assert $X == $Y",
            "py",
            "assert a == b\n",
            "smells/python-tautological-assert",
        ),
        (
            "ts",
            "pattern: console.log",
            "pattern: $OBJ.log",
            "ts",
            "logger.log(value);\n",
            "smells/ts-console-log",
        ),
    ]
    for lang, original, mutant, ext, control, rule in cases:
        path = root / "rules/ai-smells" / f"{lang}-smells.yaml"
        body = path.read_text(encoding="utf-8")
        if body.count(original) != 1:
            raise ValueError(f"Update the mutation for {rule}")
        probe = root / f"control.{ext}"
        write(probe, control)

        def hits():
            return [d["line"] for d in findings(root, probe.name) if d["rule_id"] == rule]

        before = hits()
        write(path, body.replace(original, mutant))
        try:
            after = hits()
            result = invoke(root, "test-rules", "rules")
            if before or after != [1]:
                raise ValueError((rule, before, after))
            if result.returncode != 1 or f"rule `{rule}` fired" not in result.stderr:
                raise RuntimeError((rule, "mutation survived", result.stdout, result.stderr))
            print(rule, "caught", before, after)
        finally:
            write(path, body)


def loader(root):
    write(
        root / "rules/sample.yaml",
        """id: probe/game-path
language: Cpp
severity: warning
message: Review this specific loader argument
rule:
  pattern: LoadObject<$T>($OUTER, TEXT($PATH))
constraints:
  PATH:
    kind: string_literal
    regex: '^"/Game/'
""",
    )
    cases = [
        ('LoadObject<UTexture>(nullptr, TEXT("/Game/A"));', True),
        ('LoadObject<UTexture>(nullptr,\n TEXT("/Game/A"));', True),
        ('LoadObject<UTexture>(nullptr, TEXT("/Engine/A")); Log("/Game/A");', False),
        ('LoadObject<UTexture>(nullptr, TEXT("/Engine/A"));', False),
    ]
    for index, (body, expected) in enumerate(cases):
        write(root / "asset.cpp", "void Load(){ " + body + " }\n")
        seen = [
            (d["rule_id"], d["line"])
            for d in findings(root, "asset.cpp")
            if d["rule_id"] in ("unreal/cpp-hardcoded-game-path", "probe/game-path")
        ]
        print("loader", index, "expected", expected, "observed", seen)
        wanted = [("probe/game-path", 1), ("unreal/cpp-hardcoded-game-path", 1)]
        if sorted(seen) != (wanted if expected else []):
            raise ValueError(f"Loader mismatch in case {index}")


def layout(root):
    """Vary only known token gaps. Check original byte spans, not just counts."""
    cases = [
        (
            "cpp",
            "unreal/cpp-tick-synchronous-load",
            "StaticLoadObject@(C,nullptr,path)",
            "obj.StaticLoadObject@(C,nullptr,path)",
        ),
        (
            "cpp",
            "unreal/cpp-tick-synchronous-load",
            "LoadObject@<UObject>@(nullptr,path)",
            "Other@<UObject>@(nullptr,path)",
        ),
        ("cpp", "smells/cpp-tautological-assert", "EXPECT_EQ@(n,n)", "EXPECT_EQ@(n,m)"),
        (
            "cs",
            "smells/csharp-tautological-assert",
            "Assert.AreEqual@(n,n)",
            "Assert.AreEqual@(n,m)",
        ),
        ("ts", "smells/ts-tautological-assert", "expect@(v).toBe@(v)", "expect@(v).toBe@(w)"),
        ("js", "smells/js-console-log", "console.log@(v)", "logger.log@(v)"),
        ("ts", "smells/ts-console-log", "console.log@(v)", "logger.log@(v)"),
        ("rs", "smells/rust-dbg-macro", "dbg!@(v)", "other!@(v)"),
        ("rs", "smells/rust-todo-macro", "todo!@()", "other!@()"),
        ("rs", "smells/rust-unimplemented-macro", "unimplemented!@()", "other!@()"),
    ]
    wrappers = {
        "cpp": ("void AFoo::Tick(float t) { ", " }"),
        "cs": ("class C { void F(){ ", " } }"),
        "rs": ("fn f(){ ", " }"),
    }
    folder = root / "layout"
    folder.mkdir()
    expected = []
    for i, (ext, rule, hit, quiet) in enumerate(cases):
        prefix, suffix = wrappers.get(ext, ("", ""))
        for j, gap in enumerate(["", " ", "\t", "\n", "\r\n", "/*gap*/", " /*é*/\n"]):
            call = hit.replace("@", gap)
            code = prefix + quiet.replace("@", gap) + "; "
            name = f"case{i}_{j}.{ext}"
            for _ in range(2):
                start = len(code.encode())
                expected.append((name, rule, start, start + len(call.encode())))
                code += call + "; "
            write(folder / name, code + suffix + "\n")
    write(
        folder / "controls.cpp",
        "void Actor::Tick(float dt) {\n"
        "  auto later = [] { StaticLoadObject /*gap*/ (c, nullptr, path); };\n"
        '  Log("StaticLoadObject(x)");\n'
        "  StaticLoadObject /*gap*/ (x); // lintpile-ignore[unreal/cpp-tick-synchronous-load]\n"
        "}\n",
    )
    write(
        folder / "controls.js",
        "console.log`tag`; function f(console) { console.log /*gap*/ (v); }\n",
    )
    report = json.loads(invoke(root, "check", "layout", "--no-cache", "--format", "json").stdout)
    if report["metrics"]["files_scanned"] != len(list(folder.iterdir())):
        raise ValueError("Incomplete layout probe")
    ids = {row[1] for row in cases}
    observed = []
    for d in report["diagnostics"]:
        if d["rule_id"] in ids:
            loc = d["location"]
            span = loc["span"]
            observed.append((Path(loc["path"]).name, d["rule_id"], span["start"], span["end"]))
    if sorted(observed) != sorted(expected):
        raise ValueError(
            "Layout changed a finding",
            (Counter(expected) - Counter(observed)).most_common(4),
            (Counter(observed) - Counter(expected)).most_common(4),
        )
    print("Layout:", len(expected), "matched spans and", len(expected) // 2, "quiet controls")


def trigger_variants(root):
    path = root / "rules/ai-smells/rust-smells.yaml"
    body = path.read_text(encoding="utf-8")
    unfiltered = body
    for name in ("dbg", "todo"):
        trigger = f'  triggers: ["{name}"]\n'
        if body.count(trigger) != 1:
            raise ValueError(f"Update the trigger probe for {name}")
        unfiltered = unfiltered.replace(trigger, "")
    return path, unfiltered, body


def trigger_cost(root):
    sources = root / "sources"
    sources.mkdir()
    for n in range(20):
        source = "dbg /* gap */ ! (1); todo!();" if n == 0 else "let x = 1;"
        write(sources / f"source{n}.rs", "fn run(){ " + source + " }\n")
    path, unfiltered, body = trigger_variants(root)
    baseline = None
    for variant, rules, expected in [("unfiltered", unfiltered, 20), ("filtered", body, 1)]:
        write(path, rules)
        trace = root / f"{variant}.json"
        actual = findings(root, "sources", trace)
        events = json.loads(trace.read_text(encoding="utf-8"))
        # With both triggers removed every file has at least two eligible rules.
        # Findings alone cannot detect reverting to one traversal per rule.
        if variant == "unfiltered":
            walks = sum(
                e.get("ph") == "B" and e.get("name") == "lintpile::yaml_scan" for e in events
            )
            if walks != expected:
                raise ValueError(("shared YAML walks", walks, expected))
        if baseline is not None and actual != baseline:
            raise ValueError("Trigger change altered the findings")
        baseline = actual
        for name in ("dbg", "todo"):
            rule = f"smells/rust-{name}-macro"
            calls = sum(
                e.get("ph") == "B" and e.get("args", {}).get("rule") == rule for e in events
            )
            matches = [d["line"] for d in actual if d["rule_id"] == rule]
            print(variant, rule, calls, "calls", matches)
            if calls != expected or matches != [1]:
                raise ValueError((rule, variant, calls, expected, matches))


def release_comparison(root):
    path, unfiltered, filtered = trigger_variants(root)
    files = sorted((ROOT / "crates").rglob("*.rs"))
    digest = hashlib.sha256()
    for file in files:
        rel = file.relative_to(ROOT)
        target = root / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(file, target)
        digest.update(rel.as_posix().encode() + b"\0" + target.read_bytes())
    write(root / "crates/sentinel.rs", "fn run(){ dbg /* gap */ ! (1); todo!(); }\n")
    print(len(files), "Rust files plus sentinel", digest.hexdigest())
    reference = None
    samples = {"unfiltered": [], "filtered": []}
    variants = [("unfiltered", unfiltered), ("filtered", filtered)]
    for i in range(21):
        for label, rules in variants:
            write(path, rules)
            start = time.perf_counter()
            actual = findings(root, "crates")
            elapsed = (time.perf_counter() - start) * 1000
            if reference is not None and actual != reference:
                raise ValueError("Release comparison changed findings")
            reference = actual
            if i:
                samples[label].append(elapsed)
        variants.reverse()
    if reference is None:
        raise ValueError("Release comparison produced no result")
    for name in ("dbg", "todo"):
        if not any(d["rule_id"] == f"smells/rust-{name}-macro" for d in reference):
            raise ValueError(f"Missing {name} sentinel")
    print(len(reference), "identical findings")
    for label, times in samples.items():
        print(
            label,
            "median ms",
            round(statistics.median(times), 2),
            "p95 ms",
            round(sorted(times)[18], 2),
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--release-comparison", action="store_true")
    release = parser.parse_args().release_comparison
    CLI = TARGET / ("release" if release else "debug") / EXE
    with tempfile.TemporaryDirectory(dir=TARGET) as tmp:
        project = Path(tmp)
        for name, source in [
            ("ai-smells", "crates/lintpile-smells/src/patterns"),
            ("unreal", "crates/lintpile-unreal/src/cpp/patterns"),
            ("project", "crates/lintpile-cli/rules/project"),
        ]:
            shutil.copytree(ROOT / source, project / "rules" / name)
        write(
            project / "lintpile.toml",
            '[workspace]\nvcs="none"\n[targets]\nunreal="5.5"\n'
            '[linters.yaml]\nuse_builtins=false\nrule_dirs=["rules"]\n',
        )
        if release:
            release_comparison(project)
        else:
            boundary_checks(project / "boundaries")
            expression_layout(project)
            layout(project)
            mutations(project)
            reduction(project)
            comment_reduction(project / "comments")
            loader(project)
            trigger_cost(project)
