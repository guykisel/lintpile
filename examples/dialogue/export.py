"""Explicit, trusted preparation step for two small dialogue formats. Never import the facts."""

import argparse
import json
import re
import shutil
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent


def require(ok: bool, message: str) -> None:
    if not ok:
        raise ValueError(message)


def match(pattern: str, text: str) -> tuple[str, ...]:
    result = re.fullmatch(pattern, text)
    if not result:
        raise ValueError("unsupported dialogue structure; expected the two-choice sample format")
    return result.groups()


def text_records(root: Path):
    """Only the historical fixture dialect, not a parser for arbitrary game data."""
    (read,) = match(
        r'conversation \w+\n\tbranch \w+\n\t\thas "([^"\n]+)"(?: # [^\n]+)?\n',
        (root / "dialogue.txt").read_text(encoding="utf-8"),
    )
    (write,) = match(
        r"mission \w+\n\ton accept\n\t\tconversation\n\t\t\taction\n\t\t\t\tset `([^`\n]+)`\n",
        (root / "quest.txt").read_text(encoding="utf-8"),
    )
    # A starter, then its independent follow-up. Reject resets and ambiguous jumps.
    starter = (
        r"        `[^`\n]+`\n            goto (\w+)\n            to display\n"
        r'(?:                "stock" <= 1\n)?                not (\w+)\n'
    )
    follow = (
        r"        `[^`\n]+`\n            goto (\w+)\n            to display\n"
        r"                has (\w+)\n                not (\w+)\n"
    )
    action = r"    label (\w+)\n    action\n        set (\w+)\n"
    end = r"    label (\w+)\n    `[^`\n]+`\n"
    rows = match(
        r"conversation \w+\n    choice\n" + (starter + follow) * 2 + action * 2 + end * 2,
        (root / "story.txt").read_text(encoding="utf-8"),
    )
    *options, first, first_set, second, second_set, next_a, next_b = rows
    require(len({first, second, next_a, next_b}) == 4, "duplicate destination")
    choices = []
    records = iter(options)
    for label, assigned, follow_up in [(first, first_set, next_a), (second, second_set, next_b)]:
        target, guard, after, condition, hidden = (next(records) for _ in range(5))
        require(target == label and after == hidden == follow_up, "ambiguous jumps")
        choices.append((target, guard, assigned, condition))
    return read, [write], choices


def data_records(root: Path):
    story = tomllib.loads((root / "story.toml").read_text(encoding="utf-8"))
    quest = tomllib.loads((root / "quest.toml").read_text(encoding="utf-8"))
    require(
        set(story) == {"read", "choices"} and set(quest) == {"writes", "rewards"},
        "expected story and quest tables",
    )
    require(
        isinstance(quest["writes"], list) and isinstance(quest["rewards"], dict),
        "expected writes array and rewards table",
    )
    choices = []
    for item in story["choices"]:
        require(set(item) == {"target", "hidden_by", "requires"}, "unsupported choice")
        target = item["target"]
        choices.append((target, item["hidden_by"], quest["rewards"][target], item["requires"]))
    return story["read"], quest["writes"], choices


def facts(root: Path, dialect: str, external: list[str]) -> dict[str, str]:
    if dialect == "text":
        read, writes, choices = text_records(root)
    else:
        read, writes, choices = data_records(root)
    require(len(choices) == 2, "expected two sibling choices")
    keys = [read, *writes, *external]
    require(
        all(isinstance(k, str) and re.fullmatch(r"[A-Za-z0-9 _:.-]{8,64}", k) for k in keys),
        "expected plain state keys of 8-64 bytes",
    )
    require(
        all(
            isinstance(k, str) and re.fullmatch(r"[A-Za-z_][A-Za-z_0-9]*", k)
            for row in choices
            for k in row
        ),
        "expected simple flag names",
    )
    quote = json.dumps
    options = ["option(" + ", ".join(map(quote, row)) + ")" for row in choices]
    dialogue = f"read_flag({quote(read)})\n"
    for a, b in (options, options[::-1]):
        dialogue += f"pair({a}, {b})\n"

    # Older releases have YAML but no state-key join. Export a narrower spelling fact:
    # deleting one internal letter of this read gives one distinct writer.
    neighbors = {read[:i] + read[i + 1 :] for i in range(1, len(read) - 1) if read[i].isalpha()}
    candidates = neighbors.intersection(writes)
    if len(candidates) == 1:
        writer = candidates.pop()
        dialogue += (
            f"nearby({quote(read)}, {quote(writer)}, {read in writes}, {read in external})\n"
        )
    return {
        "dialogue.py": dialogue,
        "quest.py": "".join(f"write_flag({quote(key)})\n" for key in writes),
    }


def export(root: Path, dialect: str, output: Path) -> None:
    config = (HERE / "lintpile.toml").read_text(encoding="utf-8")
    state = tomllib.loads(config)["linters"]["state_keys"]["dialogue"]
    files = facts(root, dialect, state.get("external_keys", []))
    require(set(files) == set(state["sources"]), "incomplete state source inventory")
    for folder in ("gates", "spelling"):
        require((HERE / folder).is_dir(), f"missing {folder} rules")
    output.mkdir()
    for name, text in files.items():
        (output / name).write_text(text, encoding="utf-8", newline="\n")
    for folder in ["gates", "spelling"]:
        shutil.copytree(HERE / folder, output / folder)
    shutil.copyfile(HERE / "portable.toml", output / "portable.toml")
    (output / "lintpile.toml").write_text(config, encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dialect", choices=["text", "data"])
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        export(args.source, args.dialect, args.output)
    except (OSError, ValueError, KeyError, TypeError) as exc:
        parser.error(str(exc))
