"""Generate a static reference from the latest stable CLI or a labeled source preview."""

import argparse
import html
import json
import re
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path
from urllib.parse import quote

SITE = Path(__file__).resolve().parent
REPO = "https://github.com/guykisel/lintpile"
esc = html.escape


def description(text):
    # Only single-backtick spans. Escape both code and prose, never raw HTML.
    return re.sub(r"(?<!`)`([^`\r\n]+)`(?!`)", r"<code>\1</code>", esc(text))


def source_index(checkout):
    # Use the documented CLI's Git tree, not the checkout providing the site template.
    def git(*args):
        return subprocess.check_output(["git", "-C", checkout, *args], encoding="utf-8")

    revision = git("rev-parse", "HEAD").strip()
    sources = {}
    for glob, marker in [("*.rs", "^[[:space:]]*// rule-source: "), ("*patterns/*.[yY]*[mM][lL]", "^id: ")]:
        matches = git("grep", "--no-color", "--no-column", "-n", "-e", marker, revision, "--", f"crates/*/src/{glob}")
        for line in matches.splitlines():
            _, path, number, text = line.split(":", 3)
            value = text.split(":", 1)[1].strip()
            if glob != "*.rs":
                if Path(path).parent.name != "patterns" or Path(path).suffix.lower() not in {".yaml", ".yml"}:
                    continue
                rule_id, method = value, "ast-grep"
            else:
                rule_id, method = value.split()
            if rule_id in sources:
                raise ValueError(f"Duplicate rule source: {rule_id}")
            sources[rule_id] = (f"{REPO}/blob/{revision}/{quote(path)}#L{int(number)}", method)
    return revision, sources


def guidance(url, revision):
    # Only link to the project's guides, pinned like the rule source. A catalog
    # URL is data, not permission to insert arbitrary links into the page.
    prefix = f"{REPO}/blob/main/docs/"
    if not url or not url.startswith(prefix):
        return ""
    guide = url[len(prefix):]
    if not re.fullmatch(r"[a-z0-9_-]+\.md(?:#[a-z0-9_-]+)?", guide):
        return ""
    return f'<a href="{REPO}/blob/{revision}/docs/{guide}">Rule guide ↗</a>'


def example_block(example):
    if not example:
        return ""
    return f"""<div class="example">
    <p><b>Why it matters.</b> {esc(example['why'])}</p>
    <p>Try <code>lintpile check</code> in an empty directory with this <code>lintpile.toml</code>:</p>
    <pre>{esc(example['config'])}</pre>
    <p><b>Flagged</b> · <code>{esc(example['file'])}</code></p>
    <pre>{esc(example['before'])}</pre>
    <p><b>Instead</b> · replace the file and check again</p>
    <pre>{esc(example['after'])}</pre>
    <p>{esc(example['advice'])}</p></div>"""


def rule_card(rule, sources, methods, revision, example=None):
    name = esc(rule["id"])
    if rule["id"] not in sources:
        raise ValueError(f"Missing rule source: {name}. See docs/development.md")
    source, method = sources[rule["id"]]
    technique = esc(methods[method]["name"])
    severity = esc(rule["default_severity"])
    labels = [rule["category"], rule["confidence"] + " confidence", *rule["tags"]]
    # The site can also document a release predating this catalog field.
    labels.append(rule.get("maturity", "unassessed") + " maturity")
    fix = ""
    if rule["fixable"]:
        fix = '<a class="fix" href="#fix-preview">Fix for some findings · preview and safety</a>'
    return f"""<details class="rule" id="rule-{name}" data-pack="{esc(rule['linter'])}"
    data-category="{esc(rule['category'])}" data-tags="{esc(json.dumps(rule['tags']))}">
    <summary><span><code>{name}</code><strong>{esc(rule['name'])}</strong></span>
    <small class="{severity}">{severity}</small></summary>
    <p>{description(rule['description'])}</p>
    <p class="labels">{esc(' · '.join(dict.fromkeys(labels)))}</p>
    {example_block(example)}
    {fix}
    {guidance(rule.get('docs_url'), revision)}
    <a class="technique" href="#tech-{esc(method)}">{technique}</a>
    <a href="{esc(source)}">Rule source ↗</a>
    <a href="#rule-{name}">Permalink</a></details>"""


def config_sections(schema):
    for key, spec in schema["properties"].items():
        ref = spec.get("allOf", [spec])[0].get("$ref")
        definition = schema["definitions"][ref.split("/")[-1]] if ref else spec
        fields = []
        for field, option in definition.get("properties", {}).items():
            description = option.get("description", "")
            default = json.dumps(option["default"], ensure_ascii=False) if "default" in option else ""
            if len(default) > 100 or not default:
                reference = option.get("$ref") or option.get("allOf", [{}])[0].get("$ref")
                default = reference.split("/")[-1] if reference else option.get("type", "See schema")
                if isinstance(default, list):
                    default = " or ".join(default)
            fields.append(f"<dt>{esc(field)}</dt><dd>{esc(description)} <code>{esc(default)}</code></dd>")
        yield (f'<details id="config-{esc(key)}"><summary><code>{esc(key)}</code></summary>'
               f'<p>{esc(spec.get("description") or definition.get("description", ""))}</p>'
               f'<dl>{"".join(fields)}</dl></details>')


def command_paths(checkout, cli):
    # Use the documented revision's inventory, not the template's. Older tags
    # only had flat commands and predate the Clap inventory test.
    inventory = checkout / "docs/site/commands.txt"
    if not inventory.exists():
        names = re.findall(r"^  ([a-z][a-z0-9_-]*) +", cli("--help"), flags=re.MULTILINE)
        paths = [name for name in names if name != "help"]
    else:
        paths = inventory.read_text(encoding="utf-8").splitlines()
    if "check" not in paths or len(set(paths)) != len(paths):
        raise ValueError("Missing check or duplicate command in site inventory")
    for path in paths:
        if any(part == "help" or not re.fullmatch(r"[a-z][a-z0-9_-]*", part)
               for part in path.split(" ")):
            raise ValueError(f"Invalid command path: {path!r}")
    return paths


def command_card(path, cli):
    parts = path.split(" ")
    anchor = "/".join(parts)
    help_text = cli(*parts, "--help")
    return (f'<details id="cmd-{anchor}"><summary><code>lintpile {path}</code>'
            f'</summary><pre>{esc(help_text)}</pre></details>')


def build(binary, tag, out, checkout):
    preview = tag == "preview"
    if not preview and not re.fullmatch(r"v[0-9]+\.[0-9]+\.[0-9]+", tag):
        raise ValueError("Expected a stable tag")
    binary = binary.resolve(strict=True)
    with tempfile.TemporaryDirectory() as cwd:
        Path(cwd, "lintpile.toml").touch()

        def cli(*args):
            return subprocess.check_output([binary, *args], encoding="utf-8", cwd=cwd).strip()

        if not preview and cli("--version").split()[-1] != tag[1:]:
            raise ValueError("Tag and CLI version disagree")
        rules = json.loads(cli("rules", "--format", "json"))
        schema = json.loads(cli("schema"))
        if not rules or not schema["properties"]:
            raise ValueError("Incomplete CLI data")
        help_blocks = [command_card(path, cli) for path in command_paths(checkout, cli)]

    revision, sources = source_index(checkout)
    examples_path = checkout / "docs/site/examples.toml"
    examples = tomllib.loads(examples_path.read_text(encoding="utf-8")) if examples_path.exists() else {}
    methods = tomllib.loads((SITE / "techniques.toml").read_text(encoding="utf-8"))
    cards = [
        rule_card(rule, sources, methods, revision, examples.get(rule["id"]))
        for rule in sorted(rules, key=lambda r: r["id"])
    ]
    used = {sources[rule["id"]][1] for rule in rules}
    glossary = [
        f'<details id="tech-{esc(key)}"><summary>{esc(method["name"])}</summary>'
        f'<p>{esc(method["text"])}</p></details>'
        for key, method in sorted(methods.items(), key=lambda item: item[1]["name"])
        if key in used
    ]

    def options(values):
        return "".join(f'<option value="{esc(v)}">{esc(v)}</option>' for v in sorted(set(values)))

    values = {
        "tag": "source preview" if preview else tag, "repo": REPO, "count": str(len(rules)),
        "ref": revision,
        "download": "#build-from-source" if preview else f"/releases/tag/{tag}",
        "action": "Build from source" if preview else f"Download {tag} ↓",
        "setup": ("Build the current CLI from source. The v0.1.0 binaries predate the rename." if preview
                  else "Extract the archive for Windows, Linux or macOS and add the executable to your PATH."),
        "packs": options(r["linter"] for r in rules),
        "categories": options(r["category"] for r in rules),
        "tags": options(tag for r in rules for tag in r["tags"]),
        "rules": "\n".join(cards), "techniques": "\n".join(glossary),
        "config": "\n".join(config_sections(schema)), "commands": "\n".join(help_blocks),
    }
    out.mkdir(parents=True, exist_ok=True)
    template = (SITE / "index.html").read_text(encoding="utf-8")
    page = re.sub(r"{{(\w+)}}", lambda match: values[match[1]], template)
    (out / "index.html").write_text(page, encoding="utf-8")
    (out / "version.txt").write_text(tag + "\n", encoding="utf-8")
    for name, data in [("rules", rules), ("lintpile.config.schema", schema)]:
        (out / f"{name}.json").write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    for name in ["style.css", "search.js"]:
        shutil.copyfile(SITE / name, out / name)
    print(f"Generated {tag} reference for {len(rules)} rules and {len(help_blocks)} commands")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("tag")
    parser.add_argument("output", type=Path)
    parser.add_argument("--source", type=Path, default=SITE.parents[1], help="CLI Git checkout")
    args = parser.parse_args()
    build(args.binary, args.tag, args.output, args.source)
