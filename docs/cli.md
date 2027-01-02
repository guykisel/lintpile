# Lintpile CLI guide

See the [quick start](../README.md#quick-start) for a working example and build instructions.

## Capabilities and limits

| Pack | Available today | Limits |
|---|---|---|
| files | Encoding, line endings, whitespace, merge markers, suspicious Unicode, path and metadata checks | Trailing-space edits require explicit unsafe opt-in. Review changes to data files. |
| yaml | Embedded structural rules, local overrides, complexity and clone heuristics | Debugger findings are diagnostic only. Custom rules control their own applicability. |
| arch | Cargo, Unity assembly, Unreal module and plugin boundaries, cycles and metrics | When you select a module manifest, Lintpile also reads unchanged manifests allowed by workspace filters. Optional and renamed dependency handling is incomplete. |
| unreal | INI, BuildGraph, reflected C++ and package-header analysis | Experimental. Header references and raw XML dependencies need engine validation. Native heuristics may run on generic files. |

These four build features are enabled by default. The catalog also lists checks bundled with `yaml` under their own names: [Godot signal handlers](tech-stack-coverage.md#missing-signal-handlers), [identifiers](customizing-lintpile.md#closed-identifier-catalogs) and [state keys](customizing-lintpile.md#cross-file-state-keys). See [architecture](architecture.md) and [distribution](vendoring-and-distribution.md) for standalone or reduced builds.

## Troubleshooting

| Symptom | First thing to check |
| --- | --- |
| A rule is missing | Run `lintpile rules` in the project. The [online examples](https://guykisel.github.io/lintpile/#rules?show=example) use the default build, not your local packs or overrides. |
| A rule is present but quiet | Run `lintpile context` to check engine targets. Then check [coverage](#source-coverage-and-ci), [baselines and suppressions](#where-did-the-findings-go). |
| An error didn’t fail CI | Check the advisory counts and [enforcement policy](#scan-scope-and-policy). |
| An unchanged file has a new warning | Look for a changed dependency, such as a [renamed action in a catalog](customizing-lintpile.md#closed-identifier-catalogs). |
| A fixable rule produced no patch | Compare the [default and opt-in previews](#previewing-and-applying-fixes). Not every finding has an edit. |

## Running checks

Run `lintpile context` in the project root to see the host OS and architecture, selected VCS, engine evidence and effective targets as JSON. Explicit targets win. Set `workspace.detect_targets = false` to disable engine discovery, or set `workspace.vcs` independently. See [project discovery](architecture.md#project-discovery) and the [source samples](benchmarking.md#source-samples).

`check` and `fix` resolve explicit relative files and directories from the directory where you run the CLI. For example, from `game/` under a project with `lintpile.toml`, `lintpile check -- ./level.py` selects `game/level.py`, even if the project root also has a `level.py`. A missing file is an error, not a reason to try the root copy. Reports still use project-relative names.

Use `lintpile fix --diff -- .` to preview the current directory. Omitting paths and VCS options selects the whole project. If your script previously passed project-relative names from a subdirectory, run it from the project root or pass absolute paths. Selecting a parent configuration with `--config` does not change where relative file arguments start.

For source-only checks of a built package, select the source roots (`lintpile check src plugins`) or add the known output directory to `workspace.exclude` in `lintpile.toml`. An explicit list replaces the defaults, so keep the other exclusions you need:

```toml
[workspace]
exclude = [".git/**", "target/**", "node_modules/**", "dist/**"]
```

Omit `dist/**` when auditing shipped artifacts. The directory name alone does not prove its contents are generated.

### Asset names in normalized packages

If your packaging or extraction step normalizes names to Unicode NFC, set `check_nfc_collisions = true` under `[linters.files]` (off by default). `files/cross-platform-path` then reports selected paths that would become identical, such as `Café.png` and the same name spelled with `e` followed by U+0301. This does not fold case or remove accents. With `check_case_collisions` also enabled, each already-reported case group contributes one representative. Nothing is renamed. Run a full scan before packaging: a scoped scan cannot see an unselected partner.

### Absolute paths in examples

`files/no-absolute-paths` reports hints instead of errors in Markdown, `*.test.*` and `*.spec.*` files (one final extension), and directories matching `docs`, `test`, `tests`, `*.Tests`, `fixtures`, `__tests__` or `__fixtures__` (case insensitive). The umbrella build with the `yaml` feature also reports paths in parsed comments, Rust `#[cfg(test)]` modules and Rust `#[test]` functions as hints. It does not evaluate arbitrary conditional expressions. If a line has both an example and a live path, the live path wins. Without a grammar (including the standalone files binary), comment-like text gets no special treatment. Tests can still depend on local paths. To enforce the rule everywhere, set `"files/no-absolute-paths" = "error"` under `[rules]`.

The same parser-enabled build treats JSON `description` strings as examples at recognized schema roots and along nested `properties` objects. Roots are documents declaring a supported JSON Schema dialect (draft-07, 2019-09 or 2020-12) and named entries’ object `inputSchema` with `properties` in a `tools` array. This is a narrow syntax check, not schema validation. It does not follow references or relax `default`, ordinary settings or malformed JSON.

### Rules and command examples

The [online catalog](https://guykisel.github.io/lintpile/#rules) describes the version shown on the site. Search matches words anywhere on a rule card. The pack, category and tag menus require exact matches. For example, select `arch`, `architecture` and `boundaries`, then type `Unity` to narrow the results. Choose **With examples** for before-and-after cases or **With fixes** for rules that can offer edits. Copy **Link to results** to share the current filters, including your search text. **Reset** clears them. **Permalink** links to the rule, not the filtered list.

Use `lintpile rules --format json` to see the rules loaded locally and `lintpile explain arch/forbidden-dependency` to inspect one. [Maturity](rule-authoring.md#rule-maturity) describes how far the rule has been validated. `unassessed` means no assessment is recorded. Maturity does not decide whether a finding blocks CI.

Load [extra YAML rules](rule-authoring.md#loading-extra-rules) with `lintpile check --rule-dir team-rules --rule custom.yaml`. Set `LINTPILE_RULE_DIRS` for shared directories or `LINTPILE_CONFIG` to select a project configuration.

From a checkout run `mise exec -- cargo run --locked -q -p lintpile-cli -- check --no-cache --format agent`. With the built executable on PATH use the shorter form.

```powershell
lintpile rules --format json
lintpile explain smells/rust-dbg-macro --format json
lintpile check --changed --no-cache --no-telemetry
lintpile check --staged
lintpile check --since main
lintpile check --no-cache --format sarif --output results.sarif
lintpile check --write-baseline .lintpile-baseline.json
lintpile check --baseline .lintpile-baseline.json
lintpile fix --dry-run
lintpile fix --diff
lintpile fix --dry-run --format agent
```

`explain` and `corpus --only` require exact, case-sensitive names. For an unknown name, the CLI may show a related registered rule or manifest target on stderr. A related name can mean something different (for example, a rule for another language). The command still exits with code 2 and never runs the suggested alternative.

### Select rules by tag

Use `lintpile rules --tag unreal` to list the loaded native and YAML rules with that exact tag. Add `--format json` to keep the usual catalog fields and declared defaults. `lintpile explain unreal/cpp-include-engine-h` shows the tags, owner and effective severity. A tag is not an ID prefix, pack name or target. For example, `smells/unreal-unimplemented-macro` also has the `unreal` tag.

```toml
[rule_tags]
unreal = "warning"

[rules]
"unreal/cpp-generated-include-order" = "error"
```

Tag defaults take effect after project YAML overrides: only the winning definition's tags count. Use `off`, `hint`, `info`, `warning` or `error`. If matching tags disagree, set the exact ID under `[rules]` to resolve the conflict; otherwise the command fails. The CLI warns about tags absent from the catalog, or rejects them with `--strict-rule-ids`. Names are case-sensitive.

A tag changes diagnostic severity, not which packs load. It cannot enable a missing target, bypass a pack switch, opt in to an ID-only check or add a rule directory. `off` suppresses findings and fixes but does not promise to skip all parsing or coverage checks. Other rules keep their normal policy. Suppressions and baseline allowances still use individual findings.

### Scan scope and policy

When you select a module manifest, architecture checks include unchanged manifests and report cycles and boundaries involving the selection. Git staged checks use index blobs for both sets of files and [staged project policy](vcs-inputs.md#git). Use `--config` to select external policy explicitly. Staged writes and mixed VCS and explicit path scopes are refused. Keep a full scan in CI for other workspace checks. Perforce changed and staged checks read opened workspace files. To check one pending change, run `lintpile check --changelist 123` or `lintpile check --changelist default`. Both read [current local bytes](vcs-inputs.md#perforce), not shelves. Perforce `--since N` selects paths submitted after changelist N and checks their local contents. See the [local P4 smoke test and limits](large-workspaces.md#repeatable-local-p4-test). Lore still needs live integration testing.

For file diagnostics, put `lintpile-ignore[rule/id]` in a comment on the same line. Use `lintpile-ignore-next-line[rule/id]` or `lintpile-ignore-file[rule/id]` for wider scope. The default CLI recognizes comments through the language parser. Without a grammar, put the directive immediately after a leading `//`, `#`, `--` or `;` comment prefix at the top of the file.

Commands that load a rule catalog warn on stderr when a `[rules]` override has no registered rule. For example, `"files/no-bmo" = "error"` does not change `files/no-bom`. Check the spelling and loaded packs: a shared config may name rules missing from a smaller build. An exact `"off"` override for a registered rule is valid. Use `lintpile check --strict-rule-ids` in CI (or `lintpile rules --strict-rule-ids` without scanning) to reject unknown IDs with exit code 2. Suggestions never change the configuration.

`check` exits 0 when policy permits, 1 for blocking findings and 2 for execution errors. An advisory finding can have error severity. For example, `--fail-on error` changes only the severity threshold: the default policy still excludes the `smell` category, so `smells/python-breakpoint` alone exits 0. The human report counts advisory errors by reason (shadow mode first, then excluded category, then confidence below the threshold). Other findings can still block outside shadow mode.

Use a fresh file for each `--trace-perf` capture, preferably outside scanned roots. Tracing starts before command dispatch and refuses existing files, including links to inputs. Use a separate path from other outputs. A later command error can still leave a trace.

For reviews, combine `--no-cache` (no incremental disk cache) with `--no-telemetry` (no append to the configured JSONL file). Neither changes enforcement or suppresses `--stats`. Omit explicit output, trace and baseline writers. This is not filesystem isolation: Git may refresh index metadata and staged checks can use temporary files.

Keep `--output`, the active or new baseline (`--baseline`, `workspace.baseline` or `--write-baseline`) and enabled `telemetry.jsonl_path` separate. `check` refuses detected collisions before writing any of the three. These writers must also avoid the loaded TOML configuration, its `extends` files and every loaded YAML rule file, including overridden layers outside the selected sources. When target detection is enabled, keep these writers separate from the Unity, Godot and Unreal files consulted for engine versions, even if detection was inconclusive. For staged policy this includes the working copies. A non-preview `fix` checks telemetry against the active baseline and configuration before applying edits. `fix --dry-run` and `fix --diff` do not append telemetry.

Keep reports, new baselines and enabled telemetry outside the selection. Even a clean file or cache hit is an input. Scoped checks and fixes also protect graph inputs outside the selection, such as an unchanged Unity assembly definition used to check another assembly. These inputs do not become fix targets. A full scan can select a previous run's output: write outside the scanned tree or exclude that directory consistently. `fix` checks the telemetry sink before editing; this does not forbid the requested source edits themselves.

When walking a working directory, including during graph expansion, keep these writers separate from existing `.ignore` and `.gitignore` files in visited directories and the walk root’s parents. Lintpile protects these files even if they exclude themselves or no rule matches. This does not add them to the scan. Explicit files without a directory walk, VCS-only selection and staged snapshots do not use this guard. Directory walks also protect the repository’s `info/exclude` file, including shared excludes in linked worktrees.

For Git `--changed`, the untracked-file query applies exclusions independently of a directory walk. Before writing, Lintpile asks Git for the repository excludes path and lists tracked and untracked `.gitignore` paths, even in ignored directories. This can cost an extra traversal, but protects files that exclude themselves. Both directory walks and Git `--changed` also protect the existing global excludes file resolved by the respective selector. The walker uses the `ignore` library’s global settings, while Git uses effective `core.excludesFile` configuration, including repository overrides. Defaults use `$XDG_CONFIG_HOME/git/ignore` or `~/.config/git/ignore`. These checks do not change which files are selected.

Keep outputs separate from configuration that selects these files, too. Directory walks reserve existing global, home, XDG and system config candidates used by the walker, even a lower-priority fallback. When a Git-scoped writer could modify an existing file, Lintpile protects existing system and global configuration files even if they contain only comments. It asks Git for configuration origins without requesting values, then for include paths if needed. Even inactive conditional targets can be protected. This does not walk Git storage. Resolving the system location and Windows home defaults can require `git var` from Git 2.42 or newer; use a fresh output if location discovery fails.

For Git scopes (`--staged`, `--changed`, `--since`), these writers must also avoid the active Git index, any shared split index and the files that identify the current revision. Lintpile asks Git for the active directories and paths, including in linked worktrees and with `GIT_INDEX_FILE`. It protects `HEAD`, its symbolic reference chain, `packed-refs` and loose names that would shadow a packed or unborn branch. For reftable repositories it checks the local and common table files instead of assuming loose refs.

With `--since`, a revision expression can depend on several names. On the files backend, Lintpile protects all names listed by `git for-each-ref`, including tags, symbolic aliases and loose paths that would shadow packed refs. It also protects their existing reflogs and HEAD and its log in the main and linked worktrees, so expressions such as `release@{1}` retain their history. This costs one additional Git query and identity checks for names and logs. For each other worktree with a private namespace (`refs/bisect/`, `refs/rewritten/` or `refs/worktree/`), one more scoped query protects its private names and logs, including nested names such as `worktrees/peer/refs/worktree/team/release`. Use stdout without auxiliary outputs to avoid this work. Ref names must be readable as UTF-8.

For either storage format, `--since` also checks regular files directly inside the active and common Git directories. This covers comparison inputs such as `ORIG_HEAD`, `FETCH_HEAD` and `MERGE_HEAD` even when Git does not list them as refs. Keep auxiliary files outside those directories. Plain path and workspace scans do not run Git for this check. For cross-worktree comparisons such as `worktrees/peer/HEAD@{1}`, Lintpile checks linked administrative directories under the common Git directory, including their reftable stacks when applicable. It does not scan other source trees, object stores or orphaned reflogs.

For Git `check --staged`, keep those writers separate from working copies of staged inputs, too. This includes selected deletions and unchanged graph inputs, such as a scene read because you staged its script. Lintpile checks file identity (including hard links) before writing a report, a new baseline or enabled telemetry. Use a separate output directory or stdout. Windows alternate streams are refused for these destinations.

Baseline inputs resolve from the project root; report, telemetry and new baseline paths resolve from the invocation directory. Staged checks protect the working path of the proposed baseline. Use ordinary filenames: when both names are new in one Windows directory, stream syntax and possible DOS aliases (a tilde followed by a digit) are refused conservatively. This preflight does not guard against concurrent path changes or protect arbitrary project files.

See the [workspace configuration](../lintpile.toml) and [generated schema](../schemas/lintpile.config.schema.json). Unknown configuration fields fail loading. Version 3 baselines track duplicate occurrences and scan provenance. Versions 1 and 2 still work for enforcement and read-only comparisons. [Reducing allowances](ratcheting.md) requires comparable full scans.

## Previewing and applying fixes

`fix --dry-run` counts prospective edits. `fix --diff` implies a dry run and prints a unified patch on stdout, with notices on stderr. Review the patch before running `fix` on the same paths. Unsafe edits require `--unsafe-fixes` for both preview and application.

**File hygiene edits require explicit opt-in.** Adding a final newline, normalizing line endings, removing a BOM or trimming whitespace can change embedded data, even in source files. Preview with `lintpile fix --diff --unsafe-fixes <path>`. The flag enables every unsafe fix on the selected paths. Check the whole patch and any consumers that depend on exact bytes before applying it.

For example, `files/no-bom` can flag either of these files. Start with `lintpile fix --diff example.txt`. If the preview is empty, compare `lintpile fix --diff --unsafe-fixes example.txt`:

| Input | What the opt-in preview shows | Why |
| --- | --- | --- |
| UTF-8 text with a BOM | Removal of the BOM | The remaining bytes are already UTF-8. Check whether a consumer needs the marker. |
| UTF-16 text with a BOM | No BOM removal | Dropping the marker would not convert the encoding. Re-save as UTF-8 if appropriate. |

`fix --dry-run --format agent` returns `lintpile.fix.v1` JSON with validated per-file diffs, edit and pass counts, and notices. **`fix --format agent` alone writes files.** Each notice identifies the file, action, reason and, when available, the pass and rule IDs. A skipped unsafe fix or deferred overlap is advisory. A refused file produces no patch and exits the command with status 2. Previews continue through other files. Writes stop at the first refusal and keep earlier successful replacements.

On Windows, replacing a file would discard its named data streams. After checkout, Lintpile refuses the write if it finds an attached stream (even an empty one) or cannot verify that only the default data stream exists. This requires directory listing and stream inspection support. Previews and unchanged files do not need that inspection. Preserve attached data separately before editing; Git restore does not recover it. The inspection and final source check are not a lock against concurrent changes.

## Where did the findings go?

Run `lintpile check --format json` and inspect `metrics.rule_occurrences`. Each rule
with at least one eligible finding has a row. For example:

```json
{"smells/python-breakpoint": {"eligible": 3, "suppressed": 1, "baselined": 1, "emitted": 1}}
```

Three calls matched after rule selection and severity overrides. An inline directive
hid one, the baseline covered one more and the last appears in `diagnostics`.
Duplicates count separately. Disabled rules contribute nothing. Workspace findings
count once per diagnostic, not once per related file. Only file checks use inline
suppressions. File cache hits restore that breakdown, then apply the current baseline.

`eligible = suppressed + baselined + emitted`. The existing `diagnostics_by_rule`
counts only emitted findings, including advisory ones. Read `enforcement` separately.
An absent rule does not prove it ran or that an earlier finding was fixed.
[Local telemetry](telemetry-research.md#measuring-rule-value) has the same breakdown.

## SARIF fixes

`check --format sarif` keeps findings with unsafe fixes but omits their `fixes` entries.
Only edits classified as safe for that particular match are offered. For example, a
rewrite that would remove a comment can be withheld even when the same rule offers
an edit elsewhere. If edits within one fix overlap or share a starting byte,
SARIF omits that entire fix and keeps the finding. Separate findings can still
offer competing edits. These are suggestions, not a conflict-checked edit plan.
Each safe text proposal must pass the same syntax guard as `fix` **on its own**,
using the checked bytes (including index bytes for `--staged`). For example, two
edits that only balance parentheses together can pass a batch preview but be
absent from SARIF. Conversely, one bad edit need not hide a valid sibling.
This is not a compiler or a guarantee of unchanged behavior.

Human and agent reports also omit withheld actions from fix counts, including
byte-identical proposals of either safety level. JSON keeps the raw `fix` and
adds `fix_withheld` when applicable: `unchanged`, `invalid_group`, `missing_source`,
`syntax_regression`, `byte_sensitive` or `validation_limit`. Rust consumers can use
`Diagnostic::offered_fix()` and inspect its safety. For each file the engine
checks at most eight changing safe text proposals within 16 MiB total (source plus
replacement bytes per attempt), before baseline filtering. The limit does not
restrict batch fixes. Use `fix --diff --unsafe-fixes` to review opt-in edits.

### Pixel and buffer data

`--unsafe-fixes` cannot authorize text edits on known raw pixels or external
buffer data, even if every byte decodes as UTF-8. A raw PPM (`P6`) header in
the first 8 KiB keeps the files pack from treating pixels as dialogue. Path and
size checks still run. Plain PPM (`P3`) is text. For glTF 2.0, `buffers` entries
with a positive `byteLength` and a local relative URI identify byte-sensitive
paths regardless of extension or actual length. The check retains findings and
marks the raw JSON proposals `byte_sensitive`; preview and apply skip the file.

This is positive evidence, not validation. Include the `.gltf` model in the
workspace. Scoped working checks with edit proposals look for unchanged models
using the workspace filters and ignore rules. Staged analysis takes model inputs
from the submission, not the checkout. Links, excluded or over-limit models,
malformed declarations and embedded or remote data are not evidence. No URI is
opened or fetched. Exclude other byte-sensitive assets from fixes.

## Source coverage and CI

The files pack expects text for [known text filenames](dogfood-research.md#file-classification-lessons-from-identify) such as `Dockerfile`, `Makefile`, `.editorconfig` and `Cargo.lock`, even with YAML rules disabled. Names match exactly, including case. `Dockerfile.bin` does not inherit this expectation. A matching name does not override binary detection or trigger executable-bit advice.

Python entry points (`.py` and `.pyw`, ASCII case-insensitive) use the same Python grammar, text coverage and clone eligibility on all hosts. This does not include `.pyz` archives or expand the separate literal path contract for configured identifier and state-key inventories.

With YAML rules enabled, oversized extensionless files count as incomplete because the skipped bytes could contain a supported interpreter shebang. This conservative check can include extensionless data files.

Use `lintpile check --require-source --format agent` to block when an enabled pack expects source text but the file exceeds `workspace.max_text_read_bytes`, is classified as binary or cannot be decoded as UTF-8. The gate also blocks when a required graph source is a symlink. For example, a linked Unity assembly definition cannot establish that a cycle is gone. Supply a regular file to verify the graph. Metadata-only links do not count as missed graph text. Without the flag, the gap is reported and ordinary finding policy determines the exit code. Shadow mode reports the gap and permits the check. Baseline creation refuses any of these gaps with exit 2, including in shadow mode.

For Unreal version inference, only a missing or empty `EngineAssociation` string permits a source build lookup. A numeric string such as `"5.5"` wins over `Build.version`; a JSON number does not. The build needs unsigned integer `MajorVersion` and `MinorVersion`. Only an absent `PatchVersion` defaults to zero. A repeated version field is ambiguous even if both values agree. Check `lintpile context` to diagnose discovery or set `[targets]` explicitly.

If a selected YAML check needs that version, unreadable JSON or invalid required evidence leaves coverage incomplete. The same applies if Lintpile cannot enumerate the root descriptors completely or finds multiple `.uproject` files. A complete search finding no descriptor does not require an Unreal target. The same strict check and baseline safeguards apply. The optional `source_coverage.unresolved_targets` counts affected targets, not files or findings. An explicit target, an unrelated selection or an unused build file does not create a gap. This does not require projects to declare an engine or resolve custom association strings.

An absent Unity version file does not imply a coverage gap. If `ProjectSettings/ProjectVersion.txt` exists but is unreadable, oversized or lacks a consistent editor release, `context` warns. A selected Unity-gated YAML rule or an active assembly check needing the Unity `~` folder exclusion then reports incomplete coverage, even for an unchanged graph companion. Without a resolved version, assembly analysis keeps those folders visible. Set `targets.unity` explicitly or repair the descriptor before updating a baseline.

Agent output uses `lintpile.agent.v2`. Consumers of v1 should accept the new `summary.status` value `incomplete`, check `summary.enforcement` for `pass`, `block` or `shadow`, and continue processing `findings` even when incomplete. The new `summary.source_coverage` reports `max_text_read_bytes` and mutually exclusive file counts: `over_limit`, `binary`, `invalid_utf8` and `symlink` (required graph text only; absent in older reports). All four counts include unchanged graph inputs declared as required text by an active check. Each path counts once, even when multiple checks need it. For required graph text, `binary` also counts otherwise valid UTF-8 containing a NUL anywhere in the file. File-only checks keep their usual binary detection and can still report findings on that text. For example, selecting `A.asmdef` can report one file scanned but incomplete coverage because `B.asmdef` exceeds the limit or contains invalid UTF-8. Earlier v2 reports counted binary and invalid UTF-8 files only in the selection or omitted those counters. Coverage does not establish that every file parsed successfully. JSON carries coverage and enforcement under `metrics`, SARIF under `runs[0].properties`. Human and GitHub output warn about the gap.

The gate also checks required bytes and workspace inventories:

- The files pack requires text for JavaScript and TypeScript modules including `.mjs`, `.cjs`, `.mts` and `.cts`, even without YAML rules. For Unreal localization archives and manifests, active encoding checks need bytes to decide whether an exemption applies. A readable UTF-16LE envelope can satisfy that requirement; skipping an oversized file cannot. Metadata-only assets do not count as missed source.
- `partial_inventories` counts workspace analyses missing required facts, **not files**. It can overlap with file gaps and is absent in older reports. For example, duplicate dependency fields can prevent the architecture pack from interpreting a manifest. It keeps proven edges from other manifests but cannot certify the inventory. Check manifest syntax, duplicate fields and ambiguous module names before retrying.
- `input_gaps` samples up to eight distinct relative paths and reason codes, ordered by path then code. Look at the JSON report root, agent `summary` or SARIF run `properties`. Treat reports as project data. This sample is omitted when empty and excluded from JSONL telemetry. Not all checks supply examples; gate on coverage, not the sample.
- `unreal/import-table/v1` means a required package import table was unavailable. Verify the file, package version and `linters.unreal.uasset_max_header_read_bytes`. A larger prefix can help for a supported layout, not for missing bytes or an unknown row width. Zero imports or a complete table followed by unread data need no larger prefix. With a limit above 512 KiB, workspace package reads start at 512 KiB and request a longer prefix for a known import table that fits. A long summary or unreadable name map can require the full configured prefix. Each retry checks the previous bytes, so cumulative I/O can exceed the prefix size. This does not shorten selected file loads or staged snapshot creation. `unreal/package-header/v1` means the required header could not be read. `smells/clone-source/v1` means a selected clone candidate could not be read as text.

This flag cannot verify every dependency, unsupported syntax or the completeness of a partial checkout. See [product requirements](requirements-review.md).

## Migrating an existing checkout or integration

- Point the Git remote at `https://github.com/guykisel/lintpile.git`. Use `lintpile` for the CLI and `lintpile-*` for packages, standalone binaries and hook IDs.
- Rename the project config to `lintpile.toml`. Update schema paths, the `lintpile:` block in YAML rules, `lintpile-target:` fixture directives, inline `lintpile-ignore` comments and `LINTPILE_*` environment variables. Check `lintpile context` and `lintpile explain` before enabling enforcement. The old spellings are not aliases.
- Update consumers of JSON schema identifiers and telemetry names. Regenerate derived caches and compare old baselines before replacing them. Do not discard existing suppressions or assume different tool versions produced equivalent reports.
