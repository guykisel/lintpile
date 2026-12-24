"""Read-only Unity rule experiments on controlled fixtures and pinned Boss Room."""

import argparse
import json
import re
import subprocess
import tomllib
from collections import Counter
from itertools import product
from pathlib import Path
from tempfile import TemporaryDirectory

from setup_corpus import CACHE, ROOT, validate

VERSION = "6000.0.52f1"
RUNNER = "Assets/Scripts/Infrastructure/UpdateRunner.cs"
GRAPHIC = "Assets/Scripts/VisualEffects/SpecialFXGraphic.cs"
FLAGS = {"UNITY_EDITOR", "DEVELOPMENT_BUILD", "NETCODEFORGAMEOBJECTS_1_5_2_OR_1_6_0"}
MESSAGES = {"update": "Update", "ondestroy": "OnDestroy"}


def one_edit(a, b):
    if len(a) > len(b):
        a, b = b, a
    if len(b) - len(a) > 1 or a == b:
        return False
    i = next((i for i, c in enumerate(a) if c != b[i]), len(a))
    if len(a) < len(b):
        return a[i:] == b[i + 1 :]
    return a[i + 1 :] == b[i + 1 :] or (
        a[i : i + 2] == b[i : i + 2][::-1] and a[i + 2 :] == b[i + 2 :]
    )


def suggest(word, catalog):
    if catalog is None or word in catalog or len(word) < 3:
        return None
    numbers = re.findall(r"[0-9]+", word)
    matches = [
        key for key in catalog if one_edit(word, key) and re.findall(r"[0-9]+", key) == numbers
    ]
    return matches[0] if len(matches) == 1 else None


METHOD = {
    "kind": "method_declaration",
    "has": {"field": "name", "pattern": "$NAME"},
    "inside": {
        "kind": "declaration_list",
        "inside": {
            "kind": "class_declaration",
            "has": {"field": "name", "pattern": "$OWNER"},
        },
    },
}
RULES = {
    "flag": {
        "kind": "identifier",
        "inside": {
            "any": [{"kind": "preproc_if"}, {"kind": "preproc_elif"}],
            "field": "condition",
            "stopBy": "end",
        },
    },
    "local": {"any": [{"kind": "preproc_define"}, {"kind": "preproc_undef"}]},
    "method": METHOD,
    "eligible": {
        "all": [
            METHOD,
            {"has": {"field": "returns", "pattern": "void"}},
            {
                "has": {
                    "field": "parameters",
                    "kind": "parameter_list",
                    "not": {"has": {"kind": "parameter"}},
                }
            },
            {
                "not": {
                    "has": {
                        "any": [
                            {
                                "kind": "modifier",
                                "not": {
                                    "any": [
                                        {
                                            "pattern": {
                                                "context": f"class C {{ {access} void M() {{}} }}",
                                                "selector": "modifier",
                                            }
                                        }
                                        for access in ("public", "private", "protected")
                                    ]
                                },
                            },
                            {"kind": "type_parameter_list"},
                            {"kind": "explicit_interface_specifier"},
                        ]
                    }
                }
            },
        ]
    },
}


def scan(root, version, owners, catalog):
    config = "\n---\n".join(
        json.dumps(
            {
                "id": key,
                "language": "CSharp",
                "rule": rule,
                "severity": "hint",
                "message": key,
            }
        )
        for key, rule in RULES.items()
    )
    raw = subprocess.check_output(
        [
            "ast-grep",
            "scan",
            "--inline-rules",
            config,
            "--json=compact",
            ".",
        ],
        cwd=root,
    )
    rows = json.loads(raw)
    local = {Path(r["file"]) for r in rows if r["ruleId"] == "local"}
    stats = Counter()
    results = []
    for row in rows:
        path = Path(row["file"])
        kind = row["ruleId"]
        stats[kind] += 1
        if kind == "flag":
            token = row["text"]
            if path in local:
                continue
            target = suggest(token, catalog)
            if target:
                results.append((path.as_posix(), row["range"]["start"]["line"] + 1, token, target))
        elif kind in ("method", "eligible"):
            captures = row["metaVariables"]["single"]
            name = captures["NAME"]
            target = MESSAGES.get(name["text"].lower())
            if not target:
                continue
            stats[kind + "_names"] += 1
            receiver = (path.as_posix(), captures["OWNER"]["text"])
            if kind == "eligible" and version == VERSION and receiver in owners:
                action = "implicit" if name["text"] == target else target
                results.append(
                    (receiver[0], name["range"]["start"]["line"] + 1, name["text"], action)
                )
    return stats, sorted(results)


def expect(actual, expected):
    if actual != expected:
        raise AssertionError(f"Expected {expected!r}, got {actual!r}")


def edit_controls():
    # Independently generate every single edit over a small alphabet.
    alphabet = "AB"
    words = ["".join(chars) for n in range(6) for chars in product(alphabet, repeat=n)]
    for word in words:
        edits = set()
        for i in range(len(word) + 1):
            left, right = word[:i], word[i:]
            edits.add(left + right[1:])
            edits.add(left + right[:2][::-1] + right[2:])
            for c in alphabet:
                edits.add(left + c + right)
                edits.add(left + c + right[1:])
        edits.discard(word)
        for other in words:
            expect((word, other, one_edit(word, other)), (word, other, other in edits))


def controls(root):
    edit_controls()
    expect(suggest("XYZ", {"XYA", "XYB"}), None)
    expect(suggest("AB", {"ABC"}), None)
    expect(suggest("SDK_11", {"SDK_12"}), None)
    expect(suggest("SDK_11", {"SDK_11", "SDK_11X"}), None)
    expect(suggest("BUILDER", None), None)
    expect(suggest("BUILDER", {"BUILDER", "BUILDERS"}), None)
    typo = "UNITY_ED" + "IT"[::-1] + "OR"
    source = f"""#if UNITY_EDITOR || !{typo}
#elif DEVELOPMENT_BUILD
#endif
interface I {{ void update(); }}
class Host : UnityEngine.MonoBehaviour, I {{
    void update() {{}}
    private void OnDestroy() {{}}
    static void onDestroy() {{}}
    void UPDATE(int x) {{}}
    int uPdate() => 1;
    void Update<T>() {{}}
    void I.update() {{}}
    class Nested {{ void update() {{}} }}
    // void ONDESTROY() {{}}
    string text = "void UPDATE() {{}}";
}}
class Other {{ void update() {{}} }}
class Derived : Unknown {{ public override void Update() {{}} }}
"""
    (root / "Host.cs").write_text(source, encoding="utf-8")
    (root / "Local.cs").write_text(f"#define {typo}\n#if {typo}\n#endif\n", encoding="utf-8")
    owners = {("Host.cs", "Host"), ("Host.cs", "Derived")}
    stats, findings = scan(root, VERSION, owners, FLAGS)
    expect((stats["flag"], stats["method_names"], stats["eligible_names"]), (4, 10, 4))
    expect(
        findings,
        [
            ("Host.cs", 1, typo, "UNITY_EDITOR"),
            ("Host.cs", 6, "update", "Update"),
            ("Host.cs", 7, "OnDestroy", "implicit"),
        ],
    )
    expect(scan(root, "unknown", owners, FLAGS)[1], findings[:1])
    expect(scan(root, VERSION, set(), FLAGS)[1], findings[:1])
    expect(scan(root, VERSION, owners, FLAGS | {typo})[1], findings[1:])
    expect(scan(root, VERSION, owners, None)[1], findings[1:])
    print("controls", stats)


def sample(root):
    pin = tomllib.loads((ROOT / "corpus/sources.toml").read_text())["unity-bossroom"]
    validate(root, f"https://github.com/{pin['repo']}.git", pin["rev"], pin["patterns"])
    version = (root / "ProjectSettings/ProjectVersion.txt").read_text().splitlines()[0]
    expect(version, f"m_EditorVersion: {VERSION}")
    expect(len(list(root.rglob("*.cs"))), 204)
    owners = {(RUNNER, "UpdateRunner")}
    stats, results = scan(root, VERSION, owners, FLAGS)
    expect((stats["flag"], stats["method_names"], stats["eligible_names"]), (62, 54, 39))
    expect(results, [(RUNNER, 24, "OnDestroy", "implicit"), (RUNNER, 81, "Update", "implicit")])
    print(pin["rev"], stats, results)
    with TemporaryDirectory() as temp:
        for relative, before, after in [
            (RUNNER, b"void Update()", b"void update()"),
            (GRAPHIC, b"UNITY_EDITOR", b"UNITY_EDITOr"),
        ]:
            data = (root / relative).read_bytes()
            changed = data.replace(before, after, 1)
            if data == changed:
                raise AssertionError(relative)
            copy = Path(temp) / relative
            copy.parent.mkdir(parents=True, exist_ok=True)
            copy.write_bytes(changed)
        _, mutated = scan(Path(temp), VERSION, owners, FLAGS)
        expect(
            mutated,
            [
                (RUNNER, 24, "OnDestroy", "implicit"),
                (RUNNER, 81, "update", "Update"),
                (GRAPHIC, 6, "UNITY_EDITOr", "UNITY_EDITOR"),
            ],
        )
        print("mutated", mutated)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--boss-room", action="store_true")
    args = parser.parse_args()
    with TemporaryDirectory() as folder:
        controls(Path(folder))
    if args.boss_room:
        sample(CACHE / "unity-bossroom")
