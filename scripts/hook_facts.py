"""Count pre-commit policy shapes in one inert UTF-8 document from stdin."""

import argparse
import json
import shlex
import sys
from collections import Counter

import yaml
from yaml import events

# Research inputs are small control files, not arbitrary YAML streams. Bound the
# scanner input first, then the parsed shape. Revisit on measured coverage gaps.
MAX_BYTES = 128 * 1024
MAX_EVENTS = 8192
MAX_DEPTH = 16
MAX_COMMAND = 4096
TYPES = {
    "python",
    "shell",
    "rust",
    "c",
    "c++",
    "c#",
    "yaml",
    "json",
    "text",
    "file",
    "javascript",
    "typescript",
}
LANGUAGES = {
    "system",
    "python",
    "script",
    "node",
    "rust",
    "golang",
    "docker",
    "docker_image",
    "pygrep",
    "fail",
    "unsupported",
    "unsupported_script",
}
COMMANDS = {
    "bash",
    "sh",
    "pwsh",
    "powershell",
    "python",
    "python3",
    "node",
    "ruby",
    "cargo",
    "make",
    "git",
    "rg",
    "grep",
    "shellcheck",
    "ruff",
    "eslint",
    "pre-commit",
}


def parse(raw):
    # No constructors, resolvers or alias expansion. Reject *before* composing
    # nodes, including in ignored fields. Leave scalar spelling intact.
    stream = yaml.parse(raw.decode("utf8"), Loader=yaml.BaseLoader)

    def node(start, depth):
        if depth > MAX_DEPTH:
            raise OverflowError
        if isinstance(start, events.ScalarEvent):
            return start.value
        if isinstance(start, events.SequenceStartEvent):
            values = []
            while not isinstance(item := take(), events.SequenceEndEvent):
                values.append(node(item, depth + 1))
            return values
        if isinstance(start, events.MappingStartEvent):
            fields = {}
            while not isinstance(key := take(), events.MappingEndEvent):
                if (
                    not isinstance(key, events.ScalarEvent)
                    or key.value in fields
                    or key.value == "<<"
                ):
                    raise ValueError
                fields[key.value] = node(take(), depth + 1)
            return fields
        raise ValueError

    remaining = MAX_EVENTS

    def take():
        nonlocal remaining
        remaining -= 1
        if remaining < 0:
            raise OverflowError
        item = next(stream)
        if (
            isinstance(item, events.AliasEvent)
            or getattr(item, "anchor", None) is not None
            or getattr(item, "tag", None) is not None
        ):
            raise ValueError
        return item

    def expect(kind):
        if not isinstance(take(), kind):
            raise ValueError

    expect(events.StreamStartEvent)
    expect(events.DocumentStartEvent)
    result = node(take(), 0)
    expect(events.DocumentEndEvent)
    expect(events.StreamEndEvent)
    return result


def definitions(doc, role):
    if role == "publisher":
        if not isinstance(doc, list):
            raise ValueError
        for hook in doc:
            yield "published", hook
    else:
        if not isinstance(doc, dict) or not isinstance(doc.get("repos"), list):
            raise ValueError
        for group in doc["repos"]:
            if (
                not isinstance(group, dict)
                or not isinstance(group.get("repo"), str)
                or not group["repo"]
                or not isinstance(group.get("hooks"), list)
            ):
                raise ValueError
            source = group["repo"] if group["repo"] in ("local", "meta") else "remote"
            for hook in group["hooks"]:
                yield source, hook


def command_facts(entry):
    # Only direct literal launchers. Never evaluate arguments, follow
    # wrappers, inspect a script, or infer what the command does.
    if not isinstance(entry, str) or not entry.strip():
        raise ValueError
    if len(entry) > MAX_COMMAND:
        raise OverflowError
    words = shlex.split(entry)
    if not words:
        raise ValueError
    cmd = words[0]
    yield "command:" + (cmd if cmd in COMMANDS else "other")
    if cmd in ("bash", "sh", "python", "python3") and len(words) >= 3 and words[1] == "-c":
        yield "inline:" + cmd


def hook_facts(source, hook):
    if not isinstance(hook, dict) or not isinstance(hook.get("id"), str) or not hook["id"]:
        raise ValueError
    if source in ("published", "local") and not {"entry", "language"} <= hook.keys():
        raise ValueError
    yield source
    yield from hook.keys() & {
        "files",
        "exclude",
        "types",
        "types_or",
        "stages",
        "args",
        "additional_dependencies",
    }
    for selector in ("types", "types_or"):
        labels = hook.get(selector, [])
        if not isinstance(labels, list) or not all(isinstance(t, str) for t in labels):
            raise ValueError
        for label in TYPES.intersection(labels):
            yield selector + ":" + label
    lang = hook.get("language")
    if lang is not None:
        if not isinstance(lang, str) or not lang:
            raise ValueError
        yield "language:" + (lang if lang in LANGUAGES else "other")
    entry = hook.get("entry")
    if entry is not None:
        yield from command_facts(entry)


def summarize(doc, role):
    return Counter(
        key for source, hook in definitions(doc, role) for key in hook_facts(source, hook)
    )


def analyze(stream, role):
    try:
        raw = stream.read(MAX_BYTES + 1)
        if len(raw) > MAX_BYTES:
            raise OverflowError
        return {"status": "complete", "counts": summarize(parse(raw), role)}
    except (OverflowError, RecursionError):
        return {"status": "limit"}
    except (ValueError, StopIteration, yaml.YAMLError):
        return {"status": "unsupported"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("role", choices=["publisher", "consumer"])
    role = parser.parse_args().role
    try:
        result = analyze(sys.stdin.buffer, role)
    except Exception:
        # Never send an unexpected reader or parser diagnostic to the caller.
        result = {"status": "failed"}
    print(json.dumps(result, sort_keys=True))
    sys.exit(0 if result["status"] == "complete" else 1)
