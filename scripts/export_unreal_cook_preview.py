"""Join the physical records of a trusted UE 5.9 CookList log and its stdout."""

import argparse
import json
import re
from collections.abc import Iterator
from pathlib import Path, PureWindowsPath
from runpy import run_path

load = run_path(str(Path(__file__).resolve().with_name("unreal_json.py")))["load"]

FLAGS = (
    "-run=Cook -TargetPlatform=Windows -SkipZenStore -ForceDisableSaveGlobalShaders "
    "-CookShowInstigators -CookList -unattended -nullrhi -nosound -nop4 -NoSplash "
    "-NoCrashDialog -NoAnalytics -NoShaderCompile -UTF8Output -stdout -FullStdOutLogOutput"
)
PACKAGE = r"/[\w-]+(?:/[\w-]+)+"
COMMAND = re.compile(
    r'(?P<project>"[^"\r\n]+\.uproject"|[^"\s]+\.uproject) '
    + re.escape(FLAGS)
    + rf" (?P<single>-CookSinglePackageNoRefs )?-Package=(?P<package>{PACKAGE})"
    + r" (?P<destination>.+)"
)


def destination(project: PureWindowsPath, token: str) -> tuple[PureWindowsPath, list[str]]:
    # One private sibling per invocation, never a caller-selected cook tree.
    if not re.fullmatch(r"[a-f0-9]{32}", token):
        raise ValueError("expected a fresh lowercase capture ID")
    if not re.fullmatch(r"[A-Za-z]:/(?:[\w-]+/)+[\w-]+\.uproject", project.as_posix()):
        raise ValueError("expected a simple absolute Windows project path without spaces")
    root = project.parent.parent / f"CookPreview-{token}"
    if root == project.parent:
        raise ValueError("preview directory overlaps project")
    return root, [
        f"-OutputDir={root.as_posix()}/[Platform]",
        f"-LintpileCapture={token}",
        f"-abslog={root.as_posix()}/capture.log",
    ]


STAMP = re.compile(r"\[[0-9]{4}\.\d\d\.\d\d-\d\d\.\d\d\.\d\d:\d{3}\]\[ *\d+\]")
CLOCK = r"[0-9]{2}/[0-9]{2}/[0-9]{2} [0-9]{2}:[0-9]{2}:[0-9]{2}"
OPEN = re.compile("Log file open, " + CLOCK)
CLOSED = re.compile("Log file closed, " + CLOCK)
START = "LogInit: Executing Class /Script/UnrealEd.CookCommandlet"
DONE = "LogCore: Engine exit requested (reason: Commandlet CookCommandlet_0 finished execution (result 0))"
SUCCESS = "LogInit: Display: Success - 0 error(s), 0 warning(s)"
EXIT = "LogExit: Exiting."
ENGINE = "LogInit: Engine Version: "
ARGS = "LogInit: Command Line: "
# Only a printed leaf can carry literal plus signs. PACKAGE also gates -Package.
PRINTED = rf"{PACKAGE}(?:\+[\w+-]*)?"
ROW = re.compile(rf"LogCookList: Display: ({PRINTED}), Instigator: ([^\x00-\x1f\x7f]+)")


def records(path: Path, is_log: bool) -> Iterator[str]:
    # Only LF and CRLF frame messages, never Unicode separators within them.
    with path.open("rb") as stream:
        for number, raw in enumerate(stream):
            if not raw.endswith(b"\n"):
                raise ValueError("unterminated capture record")
            line = raw[:-1].removesuffix(b"\r").decode("utf-8")
            if not number:
                line = line.removeprefix("\ufeff")
                if is_log:
                    if not OPEN.fullmatch(line):
                        raise ValueError("missing log header")
                    continue
            stamp = STAMP.match(line)
            message = line[stamp.end() :] if stamp else line
            if message.startswith("Log file open, "):
                raise ValueError("mixed runs")
            if "LogCookList:" in message and not (stamp and message.startswith("LogCookList:")):
                raise ValueError("ambiguous CookList record")
            if not stamp and (message in (START, DONE, SUCCESS, EXIT) or CLOSED.fullmatch(message)):
                raise ValueError("missing commandlet timestamp")
            yield message


def capture(path: Path, *, is_log: bool) -> tuple[str, str, dict[str, str]]:
    events = []
    rows = {}
    engine = command = last = ""
    for last in records(path, is_log):
        if last.startswith(ENGINE):
            engine = last[len(ENGINE) :]
            events.append("engine")
        elif last.startswith(ARGS):
            command = last[len(ARGS) :].strip()
            events.append("command")
        elif last.startswith("LogCookList:"):
            match = ROW.fullmatch(last)
            if not match or events != ["engine", "command", START]:
                raise ValueError("malformed or misplaced CookList record")
            package, source = match.groups()
            if package in rows:
                raise ValueError("duplicate CookList package")
            rows[package] = source
        elif last in (START, DONE, SUCCESS, EXIT):
            events.append(last)
        elif CLOSED.fullmatch(last):
            events.append("closed")
        elif last.startswith(
            (
                "LogInit: Display: Failure -",
                "LogInit: Display: Success -",
                "LogCore: Engine exit requested (reason: Commandlet",
                "LogInit: Executing Class",
                "Log file closed",
            )
        ):
            raise ValueError("unexpected commandlet status")
    expected = ["engine", "command", START, DONE, SUCCESS, EXIT]
    if is_log:
        expected.append("closed")
    if events != expected or not rows or not (CLOSED.fullmatch(last) if is_log else last == EXIT):
        raise ValueError("missing, mixed or incomplete commandlet output")
    return engine, command, rows


def export(plan: dict, log: Path, stdout: Path, token: str, revision: str, exit_code: int) -> dict:
    if exit_code != 0 or set(plan) != {"planned", "allowed"}:
        raise ValueError("require exit 0 and a separate planned scope and allowed budget")
    engine, command, rows = capture(log, is_log=True)
    if (engine, command, rows) != capture(stdout, is_log=False):
        raise ValueError("log and stdout disagree")
    args = COMMAND.fullmatch(command)
    if not args or not engine.startswith("5.9."):
        raise ValueError("unsupported command, capture ID or engine")
    path = PureWindowsPath(args["project"].strip('"'))
    _, expected = destination(path, token)
    if args["destination"] != " ".join(expected):
        raise ValueError("expected isolated CookList output and log for this capture ID")
    project = path.stem
    mode = "single" if args["single"] else "normal"
    package = args["package"]
    observed = dict(
        engine=engine, revision=revision, target="Windows", invocation=f"{project}:{mode}:{package}"
    )
    if observed != plan["planned"] or rows.get(package) != "CommandLinePackage":
        raise ValueError("scope mismatch or missing explicit package witness")
    return {
        "version": 1,
        **plan,
        "observed": observed,
        "capture": token,
        "rows": [{"package": p, "instigator": reason} for p, reason in sorted(rows.items())],
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("plan", "log", "stdout", "output"):
        parser.add_argument(name, type=Path)
    parser.add_argument("--capture", required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--exit-code", required=True, type=int)
    args = parser.parse_args()
    if not args.output.name.endswith(".unreal-cook-preview.json"):
        parser.error("use a new *.unreal-cook-preview.json output")
    data = export(
        load(args.plan), args.log, args.stdout, args.capture, args.revision, args.exit_code
    )
    payload = json.dumps(data, allow_nan=False, indent=2) + "\n"
    with args.output.open("x", encoding="utf-8", newline="\n") as stream:
        stream.write(payload)


if __name__ == "__main__":
    main()
