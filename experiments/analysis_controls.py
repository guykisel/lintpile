"""Run fixed synthetic probes with ast-grep 0.51.4. Never execute the samples."""

import json
import shutil
import subprocess
import tempfile
from decimal import Decimal
from pathlib import Path
from struct import pack, unpack
from xml.etree import ElementTree

CPP = """void A::Tick(float dt){
FPlatformProcess::Sleep(0.001f);
FPlatformProcess::Sleep(0.016f);
FPlatformProcess::Sleep(0.020f);
FPlatformProcess::Sleep(2e-2f);
FPlatformProcess::Sleep(delay);
FPlatformProcess::Sleep(0.0160000001f);
Slow();
Queue([]{ FPlatformProcess::Sleep(1.f); });
other.Slow();
}
void A::Slow(){ FPlatformProcess::Sleep(1.f); }
void B::Slow(){ FPlatformProcess::Sleep(1.f); }
"""
SLEEP = """pattern:
  context: "void f(){ FPlatformProcess::Sleep($S); }"
  selector: call_expression"""


def scan(language, source, rule):
    binary = shutil.which("ast-grep")
    if not binary:
        raise SystemExit("Install ast-grep 0.51.4 to run the optional syntax probes.")
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        path = root / ("sample.cpp" if language == "Cpp" else "sample.cs")
        path.write_bytes(source.encode())
        config = root / "probe.yml"
        body = "\n  ".join(rule.splitlines())
        config.write_text(
            f"id: probe\nlanguage: {language}\nseverity: warning\nmessage: probe\nrule:\n  {body}\n",
            encoding="utf-8",
        )
        return json.loads(
            subprocess.check_output(
                [binary, "scan", "--rule", str(config), "--json=compact", str(path)], cwd=root
            )
        )


def line(match):
    return match["range"]["start"]["line"] + 1


def contains(outer, inner):
    a, b = (m["range"]["byteOffset"] for m in (outer, inner))
    return a["start"] <= b["start"] and b["end"] <= a["end"]


def check(label, actual, expected):
    if actual != expected:
        raise ValueError(f"{label}: expected {expected!r}, got {actual!r}")
    print(label, actual)


def f32(text):
    return unpack("f", pack("f", float(text)))[0]


def cpp(source, ambiguous):
    functions = scan("Cpp", source, "kind: function_definition")
    lambdas = scan("Cpp", source, "kind: lambda_expression")
    sleeps = scan("Cpp", source, SLEEP)

    # Only the explicit, out-of-class definitions in this fixture are candidates.
    def definitions(name):
        return [f for f in functions if f["text"].split("(")[0] == f"void A::{name}"]

    def direct(fn, call):
        return contains(fn, call) and not any(contains(lam, call) for lam in lambdas)

    (tick,) = definitions("Tick")
    args = {line(m): m["metaVariables"]["single"]["S"]["text"] for m in sleeps if direct(tick, m)}
    check("unknown argument", [n for n, arg in args.items() if arg == "delay"], [6])
    nums = {n: arg.removesuffix("f") for n, arg in args.items() if arg != "delay"}
    check("written", [n for n, v in nums.items() if Decimal(v) > Decimal("0.016")], [4, 5, 7])
    check("mixed precision", [n for n, v in nums.items() if f32(v) > 0.016], [3, 4, 5, 7])
    check("rounded", [n for n, v in nums.items() if f32(v) > f32("0.016")], [4, 5])
    traces = []
    helpers = definitions("Slow")
    for call in scan("Cpp", source, "kind: call_expression"):
        if not direct(tick, call) or call["text"] not in {"Slow()", "other.Slow()"}:
            continue
        target = None
        if call["text"] == "Slow()" and len(helpers) == 1:
            (op,) = [s for s in sleeps if direct(helpers[0], s)]
            target = line(op)
        traces.append((line(call), target))
    check("helper and unresolved receiver", traces, [(8, None if ambiguous else 12), (10, None)])


def registration(field):
    source = f"""[TaskElement("Bake", typeof(Options))]
class BakeTask {{}}
class Options {{
 [TaskParameter] public int {field};
 [TaskParameter(Optional=true)] public string Label {{get;set;}}
}}"""
    task, required, optional = scan("CSharp", source, "kind: attribute")
    # Fixed declaration shapes only. No general C# binding or schema inference.
    params = {}
    for attr in (required, optional):
        ty, name, *_ = attr["lines"].split("public ")[1].split()
        params[name.rstrip(";")] = (ty, line(attr), "Optional=true" in attr["text"])
    return task["text"].split('"')[1], params


def compare_call(contract, xml, fresh=True):
    name, params = contract
    call = ElementTree.fromstring(xml)
    if not fresh or name != call.tag or "$(" in xml:
        return None
    issues = [
        key for key, (_, _, optional) in params.items() if not optional and key not in call.attrib
    ]
    for key, value in call.attrib.items():
        if key not in params or (params[key][0] == "int" and not value.isdecimal()):
            issues.append(key)
    return sorted(issues)


def contracts():
    old, new = registration("Count"), registration("Size")
    good = '<Bake Count="2"/>'
    check("fields", old, ("Bake", {"Count": ("int", 4, False), "Label": ("string", 5, True)}))
    for xml, expected in [
        (good, []),
        ("<Bake/>", ["Count"]),
        ('<Bake Count="x"/>', ["Count"]),
        ('<Bake Count="2" Label="x" Extra="a"/>', ["Extra"]),
        ('<Bake Count="$(N)"/>', None),
    ]:
        check(xml, compare_call(old, xml), expected)
    check("rename", compare_call(new, good), ["Count", "Size"])
    check("stale", compare_call(new, good, False), None)

    def enum(names):
        return {
            m["text"]
            for m in scan("CSharp", "enum Tier { " + names + " }", "kind: enum_member_declaration")
        }

    def cases(names):
        body = "".join("case Tier." + name + ": return 1;" for name in sorted(names))
        code = "class Save { int Write(Tier t) { switch(t){" + body + "default: return 0;} } }"
        return {
            m["text"].split(".")[1] for m in scan("CSharp", code, "kind: member_access_expression")
        }

    before = enum("Common,Rare")
    after = enum("Common,Rare,Mythic")
    check("unchanged codec", (after - before) - cases(before), {"Mythic"})
    check("updated codec", (after - before) - cases(after), set())
    check("line move", enum("Common,\nRare") - before, set())


if __name__ == "__main__":
    cpp(CPP, False)
    cpp(CPP + "void A::Slow(int x=0){}", True)
    contracts()
