# Developing Lintpile

Apply the [project principles](principles.md) during design, implementation and review. Identify which assumptions about the project or environment your tests exercise.

## Development checks

Start with the [verification table](quality-standards.md) for required checks and [tooling policy](../CONTRIBUTING.md#choosing-and-testing-tools) for Python 3.11+ automation. Run tasks from the checkout root. See [mise.toml](../mise.toml) for exact commands, tool versions and the checkout-local Cargo target.

Rust tracks stable with components listed in the [toolchain configuration](../rust-toolchain.toml). Run `mise exec -- hk validate` to check [hook configuration](../hk.pkl). Installing local Git hooks is optional with `mise exec -- hk install`. Pre-commit runs in check-only mode. Downstream users can consume the [pre-commit manifest](../.pre-commit-hooks.yaml) with an installed executable.

Use these tasks for faster feedback or optional analysis:

- **[Disposable Perforce server](perforce-lab.md)** — Run `mise run p4-setup` once, then `mise run p4-lab` for a scratch shell or `mise run p4-test` for end-to-end checks. Optional; not part of `verify`.
- **Python utilities** — Run `mise run check-python` for lint, format, type and unit checks. Follow the [tooling policy](../CONTRIBUTING.md#choosing-and-testing-tools) when adding automation.
- **Unit + Property (`proptest`) + Snapshot (`insta`) Tests**: `mise run test` (`cargo nextest run --locked --workspace --profile lintpile`). The [local profile](../.config/nextest.toml) reports tests still running after 15 seconds and stops a test after five minutes. For intentional long runs, omit `--profile lintpile` to use nextest defaults. GitHub CI uses `cargo test` including doc tests, not this profile.
- **Self-Check (Dogfooding)**: `mise run vet` (runs `lintpile-files`, `lintpile-smells`, `lintpile-arch` and `lintpile-unreal` without the cache against this repository)
- **Structured self-check**: `mise exec -- cargo run --quiet -p lintpile-cli -- check --no-cache --format agent`
- **Corpus Regression Check**: `mise run corpus` (or `--only ripgrep` / set `LINTPILE_LYRA_DIR` for Unreal Lyra)
- **Optional analysis**: Run `mise run install-analysis` once, then `mise run matrix`, `mise run coverage` or `mise run semver`. Fetch `origin/main` first if stale for the compatibility check.

## Check the rule you just edited

From the checkout root, use the default CLI for that worktree:

```sh
mise run cli explain project/rust-version-threshold --format json
mise run cli test-rules crates/lintpile-cli/rules/project
mise run lint-rules --format json
```

Use `test-rules` for focused fixtures. Narrowing the fixture directory for
[`lint-rules`](rule-audit.md) leaves the full registry active: rules from
other packs can appear to have no examples. Use the repository task above
for the full audit. Exit 0 can include audit warnings.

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
3. Wire it as an optional Cargo feature in `crates/lintpile-cli/Cargo.toml` and `crates/lintpile-cli/src/main.rs`.
4. Test the pack and its invariants. Add layer boundary entries in `lintpile.toml`.

## Publishing the rule catalog

GitHub Pages [generates the catalog](site/build.py) from `lintpile rules --format json`. Change the rule itself, not a separate list. The [Pages workflow](../.github/workflows/pages.yml) rebuilds on site edits and checks for updates every four hours. During the source preview, it compares the published `preview-revision.txt` with the current commit on `main`. Once a branded stable release is available, the reference follows the latest release tag instead.

Rule cards link to the documented CLI commit. Put `// rule-source: pack/rule technique` at the native check, using a key from [the technique glossary](site/techniques.toml). For built-in ast-grep rules, the top-level `id: pack/rule` line in `patterns/*.yaml` is the anchor. Keep one anchor per rule. Descriptions support single-backtick code spans, not raw HTML or general Markdown.

The site test in `mise run verify` builds the default CLI offline and generates a temporary preview against Git HEAD. Commit new rules and their anchors together before running it. To inspect the links, build the CLI from a clean commit and run `python -B docs/site/build.py target/debug/lintpile preview target/site` (use `lintpile.exe` on Windows). The generator reads committed sources, not uncommitted edits. Pass `--source` when the CLI comes from another checkout.

## Contributor guides

- [Contributing and reporting problems](../CONTRIBUTING.md)
- [Product requirements and acceptance cases](requirements-review.md)
- [Ratchet down existing findings and gate new ones](ratcheting.md)
- [FASTBuild and GameMaker research](game-dsls.md)
- [Customize Lintpile with a working example](customizing-lintpile.md) and [extension options](extending-lintpile.md)
- [Check C# and Python projects for personal data in telemetry](telemetry-research.md#checking-game-telemetry-for-personal-data)
- [Studio extension design](studio-extensions.md) and [shared framework decisions](decisions.md)
- [Rule authoring](rule-authoring.md)
- [Game development priorities and scope](game-analysis.md) and [verification limits for checks and fixes](analysis-assurance.md)
- [Failure catalog and investigation workflow](failure-catalog.md) and [transferring rules between stacks](rule-transfer.md)
- [Analysis techniques registry](analysis-techniques.md) and [tech stacks and coverage matrix](tech-stack-coverage.md)
- [Quality standards](quality-standards.md) and [benchmarking](benchmarking.md)
- [Dogfood rule research and counterexamples](dogfood-research.md)
- [Known-problem corpus](benchmarking.md#known-problem-corpus) with upstream fixtures, paired exercises and solutions, and Unreal project source
- [Scan a repository whose configuration you trust](benchmarking.md#scan-a-trusted-repository) with `mise run scan-repo pre-commit/identify`
- [Game and asset samples](benchmarking.md#games-and-content-libraries) for Tiled, glTF, Defold, libGDX and LÖVE
- [Unicode and string checks](benchmarking.md#unicode-and-string-checks) for byte spans, columns and snippets
- [Roadmap](roadmap.md), [engineering decisions](decisions.md) and [historical audit](project-audit-2026-12-23.md)
- [Prior art](prior-art-and-best-practices.md) and [research notes](research-landscape-and-theory.md)
- [Text and search library review](text-library-review.md) and [game CI preflight](game-ci-research.md)
