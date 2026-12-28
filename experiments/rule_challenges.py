"""Challenge one matcher requirement at a time in the quality task's disposable pack."""

import json
from dataclasses import dataclass
from pathlib import Path
from subprocess import TimeoutExpired


@dataclass(frozen=True, kw_only=True)
class Challenge:
    rule: str
    fixture: str
    pattern: str
    weakened: str
    positive: str
    contrast: str
    # Unique source fragment starting on the expected failure line, not a line number
    # or a directive read from the very suite under test.
    witness: str
    preceding: str | None = None
    probe_dir: str = "."


CASES = (
    Challenge(
        rule="smells/python-lbyl-dict-lookup",
        fixture="ai-smells/tests/python-smells.py",
        pattern="$DICT[$KEY]",
        weakened="$DICT[$OTHER]",
        positive="if key in data:\n    use(data[key])",
        contrast="if key in data:\n    use(data[other])",
        witness='if "mode" in cfg:\nuse(cfg["platform"])',
    ),
    Challenge(
        rule="smells/csharp-lbyl-contains-key",
        fixture="ai-smells/tests/csharp-smells.cs",
        pattern="$DICT[$KEY]",
        weakened="$DICT[$OTHER]",
        positive="class C { void F(){ if (d.ContainsKey(k)) { Use(d[k]); } } }",
        contrast="class C { void F(){ if (d.ContainsKey(k)) { Use(d[j]); } } }",
        witness='if (map.ContainsKey("fps")) {\nConsole.WriteLine(map["resolution"]);',
    ),
    Challenge(
        rule="smells/csharp-lbyl-contains-key",
        fixture="ai-smells/tests/csharp-smells.cs",
        pattern="$DICT[$KEY]",
        weakened="$OTHER[$KEY]",
        positive="class C { void F(){ if (bag.ContainsKey(k)) { Use(bag[k]); } } }",
        contrast="class C { void F(){ if (bag.ContainsKey(k)) { Use(stash[k]); } } }",
        witness=(
            'if (map.ContainsKey("fps")) {\n// Console.WriteLine(map["fps"]);\n'
            r'Console.WriteLine("map[\"fps\"]");'
            '\nConsole.WriteLine(defaults["fps"]);'
        ),
    ),
    Challenge(
        rule="smells/python-tautological-assert",
        fixture="ai-smells/tests/python-smells.py",
        pattern="assert $X == $X",
        weakened="assert $X == $Y",
        positive="assert a == a",
        contrast="assert a == b",
        witness="assert x == 42",
    ),
    Challenge(
        rule="smells/ts-console-log",
        fixture="ai-smells/tests/ts-smells.ts",
        pattern="console.log",
        weakened="$OBJ.log",
        positive="console.log(value);",
        contrast="logger.log(value);",
        witness='logger.log("keep");',
    ),
    Challenge(
        rule="smells/rust-tautological-assert",
        fixture="ai-smells/tests/rust-smells.rs",
        pattern="assert_ne!($X, $X)",
        weakened="assert_ne!($X, $Y)",
        positive="fn f(a:u32,b:u32){ assert_ne!(a,a); }",
        contrast="fn f(a:u32,b:u32){ assert_ne!(a,b); }",
        witness="assert_ne!(val, 0);",
    ),
    Challenge(
        rule="project/expression-text-split",
        fixture="project/tests/expression-split.rs",
        pattern="$TEXT",
        weakened="$OTHER",
        positive='fn f(){ let text = expr.text(); for op in ["=="] { let _ = text.split_once(op); } }',
        contrast='fn f(){ let text = expr.text(); for op in ["=="] { let _ = source.split_once(op); } }',
        witness="let _ = source.split_once(op);",
        preceding="kind: identifier",
        probe_dir="crates/lintpile-smells/src",
    ),
    Challenge(
        rule="project/expression-text-split",
        fixture="project/tests/expression-split.rs",
        pattern="$OP",
        weakened="$OTHER",
        positive='fn f(){ let text = expr.text(); for op in ["=="] { let _ = text.split_once(op); } }',
        contrast='fn f(){ let text = expr.text(); for op in ["=="] { let _ = text.split_once(separator); } }',
        witness="let _ = text.split_once(separator);",
        preceding="kind: identifier",
        probe_dir="crates/lintpile-smells/src",
    ),
)


def weaken(source: bytes, case: Challenge) -> bytes:
    """Only support one complete, unique pattern line in the copied definition."""
    if any(
        len(value.splitlines(keepends=True)) != 1 or value.strip() != value
        for value in (case.pattern, case.weakened)
    ):
        raise ValueError("expected single-line pattern values")
    lines = source.splitlines(keepends=True)
    old = f"pattern: {case.pattern}".encode()
    matches = [
        i
        for i, line in enumerate(lines)
        if line.strip().removeprefix(b"- ") == old
        and (case.preceding is None or (i > 0 and lines[i - 1].strip() == case.preceding.encode()))
    ]
    if len(matches) != 1:
        raise ValueError(f"expected one exact pattern line for {case.pattern!r}")
    index = matches[0]
    lines[index] = lines[index].replace(old, f"pattern: {case.weakened}".encode(), 1)
    return b"".join(lines)


def witness_line(source: str, fragment: str) -> int:
    lines = [line.strip() for line in source.splitlines()]
    wanted = fragment.splitlines()
    starts = [i + 1 for i in range(len(lines)) if lines[i : i + len(wanted)] == wanted]
    if len(starts) != 1:
        raise ValueError(f"expected one fixture location for {fragment!r}, got {starts}")
    return starts[0]


def check_controls(root, invoke, case, *, weakened):
    # Don't let the positive example supply a file-wide trigger for its neighbor.
    probe = root / case.probe_dir / ("control" + Path(case.fixture).suffix)
    probe.parent.mkdir(parents=True, exist_ok=True)
    for source, expected in [(case.positive, [1]), (case.contrast, [1] if weakened else [])]:
        probe.write_bytes((source + "\n").encode())
        run = invoke(
            root,
            "check",
            "--shadow",
            "--no-cache",
            "--format",
            "agent",
            str(probe.relative_to(root)),
        )
        report = json.loads(run.stdout)
        # Shadow mode can exit successfully even when the source was unreadable.
        summary = report["summary"]
        if (
            run.returncode
            or summary["files_scanned"] != 1
            or summary["status"] not in ("clean", "violations")
        ):
            raise ValueError(f"incomplete scan of {probe.name}: {run.stderr}")
        actual = [hit["line"] for hit in report["findings"] if hit["rule_id"] == case.rule]
        if actual != expected:
            raise ValueError(
                f"{source!r}: expected lines {expected}, got {actual} (weakened={weakened})"
            )


def check_suite(root, invoke, case: Challenge | None = None):
    suite = invoke(root, "test-rules", "rules")
    audit = invoke(root, "lint-rules", "rules", "--format", "json")
    errors = [f for f in json.loads(audit.stdout)["findings"] if f["severity"] == "error"]
    if ", 0 assertion(s)," in suite.stdout:
        raise ValueError("empty assertion suite")
    if case is None:
        if suite.returncode or audit.returncode or errors:
            raise ValueError(("expected passing fixtures", suite.stdout, suite.stderr, errors))
        return
    if not suite.returncode and not audit.returncode and not errors:
        raise AssertionError(
            f"{case.rule}: unprotected {case.pattern!r} -> {case.weakened!r}; "
            f"try ok: {case.rule} in {case.fixture}\n{case.contrast}"
        )

    fixture = case.fixture
    line = witness_line((root / "rules" / fixture).read_text(encoding="utf-8"), case.witness)
    message = f"expected `ok: {case.rule}` on line {line}, but rule `{case.rule}` fired"
    expected = f"FAIL {fixture}:{line}: {message}"
    if (
        suite.returncode != 1
        or audit.returncode != 1
        or expected not in suite.stderr.replace("\\", "/").splitlines()
        or not any(
            f["code"] == "rule-audit/fixture"
            and f["fixture"] == fixture
            and f["line"] == line
            and f["message"] == message
            for f in errors
        )
    ):
        raise ValueError(("expected both commands to report", expected, suite.stderr, errors))
    return f"{fixture}:{line}"


def challenge_rules(root, invoke, rule=None):
    cases = [case for case in CASES if rule is None or case.rule == rule]
    if not cases:
        raise ValueError(f"No seeded challenge for {rule}")
    context = "baseline"
    try:
        check_suite(root, invoke)
        for case in cases:
            context = f"{case.rule} {case.pattern!r} -> {case.weakened!r}"
            fixture = root / "rules" / case.fixture
            definition = fixture.parent.parent / (fixture.stem + ".yaml")
            original = definition.read_bytes()
            check_controls(root, invoke, case, weakened=False)
            mutant = weaken(original, case)
            try:
                definition.write_bytes(mutant)
                check_controls(root, invoke, case, weakened=True)
                location = check_suite(root, invoke, case)
            finally:
                definition.write_bytes(original)
                if definition.read_bytes() != original:
                    raise ValueError("could not restore copied definition")
                check_controls(root, invoke, case, weakened=False)
                check_suite(root, invoke)
            print(case.rule, case.pattern, "->", case.weakened, "caught at", location)
    except (OSError, ValueError, RuntimeError, KeyError, TimeoutExpired) as error:
        raise ValueError(f"inconclusive {context}: {error}") from error
