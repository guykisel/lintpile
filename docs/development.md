# Developing Lintpile

Apply the [project principles](principles.md) during design, implementation and review. Identify which assumptions about the project or environment your tests exercise.

## Development checks

Prefer Python 3.11+ and the standard library for cross-platform repository utilities. Keep platform-specific wrappers small. See the [corpus guide](benchmarking.md) for sample setup and text checks.

Run `mise run verify` for the standard checks. Corpus, schema and feature checks are separate.

Development utility versions and the checkout-local Cargo target (`CARGO_TARGET_DIR`) are set in `mise.toml`. Use `mise` to reproduce the development environment.

- **Python utilities** — Run `mise run check-python` for lint, format, type and unit checks. Follow the [tooling policy](../CONTRIBUTING.md#choosing-and-testing-tools) when adding automation.
- **Typecheck**: `mise run check` (`cargo check --workspace --all-targets`)
- **Unit + Property (`proptest`) + Snapshot (`insta`) Tests**: `mise run test` (`cargo nextest run --workspace`)
- **Inline Rule Fixture Tests (`ruleid:` / `ok:` / `.fixed`)**: `mise run test-rules`
- **Format + Clippy + Dependency Audit**: `mise run lint` (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo deny check`)
- **Self-Check (Dogfooding)**: `mise run vet` (runs `lintpile-files`, `lintpile-smells`, `lintpile-arch` and `lintpile-unreal` without the cache against this repository)
- **Structured self-check**: `mise exec -- cargo run --quiet -p lintpile-cli -- check --no-cache --format agent`
- **Corpus Regression Check**: `mise run corpus` (or `--only ripgrep` / set `LINTPILE_LYRA_DIR` for Unreal Lyra)
- **Regenerate Config JSON Schema** (after any `LintpileConfig` change): `mise run schema`

After any code or rule change, verify **`mise run test`**, **`mise run test-rules`**, **`mise run lint`**, and **`mise run vet`** all exit `0`.

---

After configuration changes, run `mise run schema` and `mise run schema-check`. For packaging or feature changes also run `mise run features`. The [roadmap](roadmap.md) tracks remaining validation work.

## Diagnostics and performance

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
3. **Pure rule crates**: Linter crates (`lintpile-files`, `lintpile-arch`, and future rule packs) MUST NOT call `std::fs` directly — read bytes/metadata from `FileContext` and workspace files via `WorkspaceContext.fs` (`ReadOnlyFs`).
4. **Strict crate layering**:
   - `lintpile-core` depends on ZERO other `lintpile-*` crates.
   - Linter crates depend only on `lintpile-core` (plus optional `lintpile-app` behind `feature = "standalone"` for standalone binaries).
   - `lintpile-app` owns the shared CLI runner; `lintpile-cli` is a thin feature-gated umbrella binary.
5. **Autofix safety**:
   - Keep local checks read-only. Verify the initial bytes, a golden result, reparse validity for supported syntax and a second run. Include behavior-sensitive examples such as operator precedence and multiline strings. A refused fix must leave that file intact.
   - Reproduce CLI defects in temporary projects. Assert exit status, diagnostics and bytes on disk. Compare warm and uncached checks for rule-loading changes.
   - Classify fixes accurately as `FixSafety::Safe` vs `FixSafety::Unsafe`.
   - Every safe autofix MUST converge to a fixed point (`fix(fix(x)) == fix(x)`).
   - Any non-trivial parser or edit algorithm should include `proptest` invariants and (where bounded) a `#[cfg(kani)]` proof harness.
6. **No brittle regexes**: Always prefer structural AST combinators (`kind`, `pattern`, `has`, `inside`, `all`/`any`/`not`) in YAML rules over `regex:` — reserve `regex:` strictly for matching inside string literals or identifier naming conventions.
7. **File hygiene**: UTF-8 without BOM, LF (`\n`), final trailing newline, no trailing whitespace (except Markdown), no hardcoded machine absolute paths.

---

## Adding rules and standalone linters

### Adding a Tier 1 Declarative YAML Rule (Preferred for Structural Multi-Language Patterns)
1. Follow the [rule authoring guide](rule-authoring.md). Add or edit a rule file under the owning topic’s `patterns/` directory (or `crates/lintpile-cli/rules/project/` for repository policy).
2. If adding a new built-in YAML file, register it in the [smells](../crates/lintpile-smells/src/patterns/mod.rs) or [Unreal](../crates/lintpile-unreal/src/cpp/patterns/lib.rs) registry so single-binary vendored builds include it automatically.
3. Add inline `ruleid: <id>` and `ok: <id>` fixtures (and optional `.fixed.<ext>` golden file) under the adjacent `tests/` directory.
4. Run `mise run test-rules` and `mise run vet`.

### Adding a Tier 2 Native Rust Linter Pack (Publishable Standalone + Bundled in `lintpile`)
1. Create `crates/lintpile-<name>/` implementing `lintpile_core::Linter`.
2. Add optional `standalone = ["dep:lintpile-app"]` feature and `[[bin]] name = "lintpile-<name>"` (15-line `src/main.rs`) for a standalone workspace build. Review [publication prerequisites](vendoring-and-distribution.md) separately.
3. Wire it as an optional Cargo feature in `crates/lintpile-cli/Cargo.toml` and `crates/lintpile-cli/src/main.rs`.
4. Add unit tests, `proptest` invariants, and layer boundary entries in `lintpile.toml`.
