# Developing Lintpile

Apply the [project principles](principles.md) during design, implementation and review. Identify which assumptions about the project or environment your tests exercise.

## Development checks

Start with the [verification table](quality-standards.md) for required checks and [tooling policy](../CONTRIBUTING.md#choosing-and-testing-tools) for Python 3.11+ automation. Run tasks from the checkout root. See [mise.toml](../mise.toml) for exact commands, tool versions and the checkout-local Cargo target.

Rust tracks stable with components listed in the [toolchain configuration](../rust-toolchain.toml). Run `mise exec -- hk validate` to check [hook configuration](../hk.pkl). Installing local Git hooks is optional with `mise exec -- hk install`. Pre-commit runs in check-only mode. Downstream users can consume the [pre-commit manifest](../.pre-commit-hooks.yaml) with an installed executable.

Use these tasks for faster feedback or optional analysis:

- **[Disposable Perforce server](perforce-lab.md)** — Run `mise run p4-setup` once, then `mise run p4-lab` for a scratch shell or `mise run p4-test` for end-to-end checks. Optional; not part of `verify`.
- **Python utilities** — Run `mise run check-python` for lint, format, type and unit checks. Follow the [tooling policy](../CONTRIBUTING.md#choosing-and-testing-tools) when adding automation.
- **Unit + Property (`proptest`) + Snapshot (`insta`) Tests**: `mise run test` (`cargo nextest run --locked --workspace --profile lintpile`). The [local profile](../.config/nextest.toml) reports tests still running after 15 seconds and stops a test after five minutes. For intentional long runs, omit `--profile lintpile` to use nextest defaults. GitHub CI uses `cargo test` including doc tests, not this profile.
- **Self-check**: `mise run vet` checks this repository without the cache. Like CI, it uses [`--require-source`](cli.md#source-coverage-and-ci) to fail on incomplete source coverage even when no findings block the check. This does not guarantee that every file parsed successfully.
- **Structured self-check**: `mise exec -- cargo run --quiet -p lintpile-cli -- check --no-cache --format agent`
- **Corpus Regression Check**: `mise run corpus` (or `--only ripgrep` / set `LINTPILE_LYRA_DIR` for Unreal Lyra)
- **Optional analysis**: Run `mise run install-analysis` once, then `mise run matrix`, `mise run coverage` or `mise run semver`. Fetch `origin/main` first if stale for the compatibility check.

## Check CLI write guards

`mise run vet` and CI run the [write guard check](../crates/lintpile-cli/examples/write_guards.rs)
against [the CLI implementation](../crates/lintpile-app/src/lib.rs). To check a disposable copy:

```sh
mise exec -- cargo run --quiet --locked -p lintpile-cli --example write_guards -- path/to/copy.rs
```

For engine consumers, `RunResult::recorded_baseline()` replaces the public
`provenance` field. It borrows counts and evidence captured together before
report edits. Unrecorded and incomplete runs return `None`. A scoped record
can be saved, but only a verified full comparison with external confirmation
can produce a reduction in the [application](../crates/lintpile-app/src/baseline.rs).

Move `base.save` before `baseline::Snapshot::try_from(&result)?`, or move
`fs::write` before the overwrite refusal in `cmd_init` (after constructing
`starter`). A bypass reports byte offsets in the copy. The [paired
controls](../crates/lintpile-cli/tests/write_guards.rs) distinguish a refusal
in both arms from a branch-local binding that cannot reach the write. They
also reject substituting a different run or rebinding the checked value.

This checks written structure, not runtime safety. The adapter starts at the
containing block, treats `bail!` as terminating and follows normal completion
of the listed setup operations. An unfamiliar statement or changed write
inventory fails for review, not as a confirmed bypass. When refactoring,
classify any new effects and keep the independent behavioral tests. Never
infer file identity or race freedom from the presence of a guard.

## Check split Rust integration tests

Before moving a test module, compare the files on disk with the declarations
in the integration binaries. Cargo's test list alone cannot name an omitted
file. From a trusted, complete checkout with Bash, try this opt-in
[inventory](../crates/lintpile-arch/examples/test_inventory.rs):

```sh
mise exec -- cargo metadata --locked --no-deps --format-version 1 |
  mise exec -- cargo run --locked -q -p lintpile-arch --example test_inventory -- lintpile-cli
mise exec -- cargo test --locked -p lintpile-cli --tests -- --list
mise exec -- cargo test --locked -p lintpile-arch --example test_inventory
```

Use fresh local metadata only: its manifest paths select the directories read.
The trial counts direct routes from Cargo test targets to top-level
`#[test]` functions in `tests/` files, not test executions. It follows
`mod name;` and simple relative `#[path = "..."]` declarations.
Check both routes before removing a duplicate. Exit 1 means at least one
unregistered or multiply registered file. Exit 2 means unknown or incomplete,
including feature-gated roots like the CLI's, nested module chains, inline
modules and module-level macro calls. The CLI inventory should show a
potential owner for each file even when the active configuration is unknown.
Exit 0 covers only supported declarations, not custom harnesses, generated
tests, files missing from the checkout or other Cargo feature combinations.

## Check Lintpile's own policy

Run `mise run test-policy` after editing [layer boundaries](../lintpile.toml)
or [project rules](../crates/lintpile-cli/rules/project). This selects the
[repository policy tests](../crates/lintpile-cli/tests/regression/repository_policy.rs)
from the normal CLI suite. Unlike a clean self-scan, these checks require
known violations to fire under the real configuration.

- For a new `project/` rule, add a positive path and a quiet control to the
  route table. Use production filenames, not just inline fixture names.
  Expected rule IDs and lines come from the cases, not the YAML selectors.
- For a new layer, update the crate groups and expected bans. Synthetic
  manifests exercise both directions of each pair. A quiet edge means no
  **direct ban**, not approval of the dependency. Still review optional and
  target-specific dependencies separately.

## Check the rule you just edited

For repeated **native** edits, start with the owning pack's library test
if it exercises the change. Run the relevant example from the checkout root:

```sh
mise exec -- cargo test --locked -p lintpile-arch --lib paths_respect_components_groups_and_scope
mise exec -- cargo test --locked -p lintpile-unreal --lib generated_include_
```

Check that the filter ran the intended tests (one Rust path test or two
Unreal header tests). For example, the path test matches `std::r#fs` but
not `std::r#fsExtra`. A newly built pack test can cost more than rerunning
an already built CLI. Use the CLI first for configuration or routing changes:
a library test cannot tell you whether the project selected the rule.

For an end-to-end check, confirm the rule ID, path, span and finding count
through the CLI on a positive and a quiet control. A clean self-scan cannot
exercise a game header excluded from discovery. Keep
[full verification](quality-standards.md).

For **YAML** rules, use the default CLI for that worktree:

```sh
mise run cli explain project/rust-version-threshold --format json
mise run cli test-rules crates/lintpile-cli/rules/project
mise run lint-rules --format json
```

Use `test-rules` for focused fixtures. Narrowing the fixture directory for
[`lint-rules`](rule-audit.md) leaves the full registry active: rules from
other packs can appear to have no examples. Use the repository task above
for the full audit. Exit 0 can include audit warnings.

For **built-in YAML** run `mise exec -- cargo test --locked -p lintpile-cli --test regression published_yaml`.
The [pack policy](../crates/lintpile-cli/tests/regression/pack_policy.rs)
compares each rule's disk and embedded origins, rejects changed definitions
and requires both a finding and a quiet fixture. It then runs the fixtures
against the binary alone. If a new file passes locally but has only a disk
origin, check that it is a direct child of the owning pattern directory and shipped by Cargo. Project rules and downstream
overrides are outside this check.

`mise run cli` forwards CLI flags including `--help` and runs
`cargo run --quiet --locked -p lintpile-cli --` in this checkout.
Like other repository tasks it starts at the **checkout root**, even when
called from below it. Use checkout-relative paths with the task. For example,
from `game/`, `mise run cli check game/level.py` selects the same file as
[invoking the binary directly](cli.md#running-checks) with `lintpile check level.py`.
Confirm paths in `fix --diff` before writing.

A failed build stops the check.
A raw executable can still be present after a failed build or come from a
different feature set. Check the exit status before consuming stdout.
During a batch of **external** YAML and fixture edits, you can reuse the
same successful build if its code, embedded rules and features stay fixed.
Check a positive and a quiet case. Rebuild for native or embedded edits.
Keep the full verification step.

Cargo normally uses [modification times](https://doc.rust-lang.org/cargo/reference/unstable.html#checksum-freshness).
A same-size source edit with the old timestamp restored left `explain`
showing the previous Godot rule name in [a Windows test](https://github.com/guykisel/lintpile/issues/262).
If timestamps are suspect, use a **new, empty** target directory and check
for a distinguishing change, for example:

```sh
mise exec -- cargo run --quiet --locked --target-dir target/fresh-probe -p lintpile-cli -- explain godot/missing-signal-handler --format json
```

## Finishing one reviewed pull request

For work split across branches, [check the combined result](concurrent-changes.md#check-the-combined-result)
before landing. A clean merge doesn't establish that both changes still work.

Use the [landing instructions](concurrent-changes.md#finishing-one-reviewed-pull-request) for pinned preflight, squash and push checks.

### When a stack position does not reset

If `finish-pr` refuses the lowest open PR, [check the full stack history](concurrent-changes.md#when-a-stack-position-does-not-reset) before retrying. An earlier layer might still be unmerged.

## Diagnostics and performance

Development and test builds keep line tables for dependencies outside the workspace. This saves disk space while retaining source locations in backtraces. Workspace crates keep their normal debug settings. To inspect dependency variables, set the following in local `.cargo/config.toml` (Cargo configuration overrides the manifest):

```toml
[profile.dev.package."*"]
debug = "full"
```

- **Structured diagnostics**: `lintpile check --no-cache --format agent` emits structured JSON (`lintpile.agent.v2`) with optional spans, source snippets, `fix.safety`, structured `hint.steps`, and `recommended_next_command`. Read findings, source coverage and enforcement separately. Use `--require-source` to block oversized, binary or invalid UTF-8 inputs at expected source paths.
- **Inspect any rule**: `lintpile explain <rule_id> --format json`
- **List all rules**: `lintpile rules --format json`
- **Performance profiling**:
  1. Capture trace: `lintpile --trace-perf perf.json check`
  2. Summarize bottlenecks as JSON: `lintpile trace-summary perf.json --format json`
  3. Use `check --stats` for slow files. Inspect per-span `p95_ms` / `max_ms` / `total_ms` without needing a GUI.

---

## Architectural invariants

Review [layer boundaries](architecture.md) manually for optional, renamed and target-specific dependencies. Use [quality standards](quality-standards.md) for acceptance checks.

1. **`unsafe_code = "forbid"`** across the entire workspace.
2. **`clippy::unwrap_used = "deny"`** and **`clippy::pedantic = "warn"`** in non-test code (`allow-unwrap-in-tests = true` in `clippy.toml`).
3. **Layering**: Follow the [crate boundaries](architecture.md#boundaries). Rule logic reads through the supplied contexts. Keep writes in the engine.
4. **Autofix**: Follow the [safe edit criteria](quality-standards.md#what-qualifies-as-safe). Reproduce CLI defects in temporary projects. Compare warm and uncached checks for rule-loading changes.
5. **Matching**: Follow the [structural rule guide](rule-authoring.md#structural-example).
6. **File hygiene**: UTF-8 without BOM, LF (`\n`), final trailing newline, no trailing whitespace (except Markdown), no hardcoded machine absolute paths.

---

## Adding rules and standalone linters

### Adding a Tier 1 Declarative YAML Rule (Preferred for Structural Multi-Language Patterns)
Follow the [rule authoring guide](rule-authoring.md) for placement, registration and fixtures. Use the [focused commands](#check-the-rule-you-just-edited) during development.

### Adding a Tier 2 Native Rust Linter Pack (Publishable Standalone + Bundled in `lintpile`)
1. Create `crates/lintpile-<name>/` implementing `lintpile_core::Linter`.
2. Add optional `standalone = ["dep:lintpile-app"]` feature and `[[bin]] name = "lintpile-<name>"` (`src/main.rs`) for a standalone workspace build. Review [publication prerequisites](vendoring-and-distribution.md) separately.
3. Register it in `crates/lintpile/src/stock.rs` behind an optional feature in `crates/lintpile/Cargo.toml`. Forward that feature in `crates/lintpile-cli/Cargo.toml`.
4. Test the pack and its invariants. Add layer boundary entries in `lintpile.toml`.

### Adding a native file text check

Add one Rust source directly in the [metadata, encoding or text pass](rule-authoring.md#native-packs). For text, follow [the conflict check](../crates/lintpile-files/src/native/text/20_conflicts.rs): declare `RULE` with its switch and typed callback. Use `Text` for decoded files, `Newlines` for the configured line ending or `Examples` for lazy path-example spans. Report through the supplied reporter. Filenames sort in execution order. Put helpers in subdirectories. Test the new ID, observable hit and quiet control through `FilesLinter`, not just the callback. Run `rustfmt --edition 2024` on the module directly; `cargo fmt` cannot see generated module lists.

[Build discovery](../crates/lintpile-discovery/src/lib.rs) reads only direct members of trusted pack directories. Cargo watches directory membership, so adding or removing a file needs no registry edit. Keep experiments and private checks outside these directories: even untracked matching files can enter a local build. Project YAML still loads at runtime, never as a build input. No native code is loaded from a project being checked.

## Publishing the rule catalog

GitHub Pages [generates the catalog](site/build.py) from `lintpile rules --format json`. Change the rule itself, not a separate list. The [Pages workflow](../.github/workflows/pages.yml) rebuilds on site edits and checks for updates every four hours. During the source preview, it compares the published `preview-revision.txt` with the current commit on `main`. Once a branded stable release is available, the reference follows the latest release tag instead.

Rule cards link to the documented CLI commit. For a rule guide, use a first-party `https://github.com/guykisel/lintpile/blob/main/docs/guide-name.md#section` URL in rule metadata. Pages pins that link to the same commit. Other URLs are not rendered on cards.

For a runnable comparison, add a [worked example](site/examples.toml) keyed by rule ID. Explain the risk, show the minimal configuration, pair a flagged file with a quiet alternative and state what still needs testing in the engine. The site tests run the CLI against both inputs, not the example code itself.

**Source anchors.** Put `// rule-source: pack/rule technique` at the native check, using a key from [the technique glossary](site/techniques.toml). For built-in ast-grep rules, the top-level `id: pack/rule` line in `patterns/*.yaml` is the anchor. Keep one anchor per rule. Descriptions support single-backtick code spans, not raw HTML or general Markdown.

When adding or renaming a command, update [the site command paths](site/commands.txt) in Clap declaration order. List a parent before its children, with one space between path segments. Omit aliases, hidden commands and generated help. The app test compares this list with Clap and checks that each path accepts `--help`. The site uses the documented checkout's list and binary, falling back to formatted help for older releases without the list.

Run `mise exec -- python -B -m unittest scripts.test_site` to check the generated site without a browser. The test extracts HTML IDs, local fragment links and card IDs into a temporary JSON file. [Project settings](../scripts/site-references.toml) use Lintpile’s [identifier checks](customizing-lintpile.md#closed-identifier-catalogs) to catch duplicate anchors, broken fragments and missing or extra cards against `rules.json`. This does not check external URLs.

[Navigation tests](../scripts/site-navigation.test.mjs) run the published JavaScript with Node’s built-in test runner and simulated DOM events. They test shared links, repeated navigation and reset across reloads, not layout or native browser history. No npm install is needed. Use Node.js 22+ on PATH (provided by mise locally and the runner image in CI).

The site test in `mise run verify` builds the default CLI offline and generates a temporary preview against Git HEAD. Commit new rules and their anchors together before running it. To inspect the links, build the CLI from a clean commit and run `python -B docs/site/build.py target/debug/lintpile preview target/site` (use `lintpile.exe` on Windows). The generator reads committed sources, not uncommitted edits. Pass `--source` when the CLI comes from another checkout.

## Contributor guides

[Find a guide by task](README.md) for usage, rule authoring, performance measurements, releases and research. See [Contributing](../CONTRIBUTING.md) to report a problem or propose a change.
