# AGENTS.md — vetkit

`vetkit` is an **agent-first, vendoring-friendly** Rust monorepo for an extensible static analysis and linting framework combining Tier 1 declarative YAML structural rules (`ast-grep` / `tree-sitter` in `rules/` and `crates/vetkit-yaml`) with Tier 2 native Rust rule packs (`crates/vetkit-files`, `crates/vetkit-arch`, and future Unreal/game-dev linters).

---

## 1. Fast Verification Loops (Always Run via `mise`)

Tool versions and environment variables (`CARGO_TARGET_DIR`) are pinned in `mise.toml`. Always execute commands through `mise`:

- **Typecheck**: `mise run check` (`cargo check --workspace --all-targets`)
- **Unit + Property (`proptest`) + Snapshot (`insta`) Tests**: `mise run test` (`cargo nextest run --workspace`)
- **Inline Rule Fixture Tests (`ruleid:` / `ok:` / `.fixed`)**: `mise run test-rules`
- **Format + Clippy + Dependency Audit**: `mise run lint` (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo deny check`)
- **Self-Check (Dogfooding)**: `mise run vet` (runs `vetkit-files`, `vetkit-yaml`, and `vetkit-arch` against this repository)
- **Agent-Structured Self-Check**: `mise exec -- cargo run --quiet -p vetkit-cli -- check --format agent`
- **Corpus Regression Check**: `mise run corpus` (or `--only ripgrep` / set `VETKIT_LYRA_DIR` for Unreal Lyra)
- **Regenerate Config JSON Schema** (after any `VetkitConfig` change): `mise run schema`

After any code or rule change, verify **`mise run test`**, **`mise run test-rules`**, **`mise run lint`**, and **`mise run vet`** all exit `0`.

---

## 2. Agent-First Commands for Debugging & Performance Profiling

- **Structured diagnostics**: `vetkit check --format agent` emits compact, deterministic JSON (`vetkit.agent.v1`) with exact spans, source snippets, `fix.safety`, structured `hint.steps`, and `recommended_next_command`.
- **Inspect any rule**: `vetkit explain <rule_id> --format json`
- **List all rules**: `vetkit rules --format json`
- **Autonomous performance profiling**:
  1. Capture trace: `vetkit --trace-perf perf.json check`
  2. Summarize bottlenecks as JSON: `vetkit trace-summary perf.json --format json`
  3. Inspect `slowest_files` and per-span `p95_ms` / `max_ms` / `total_ms` without needing a GUI.

---

## 3. Architectural Invariants (Enforced Automatically by `vetkit-arch` & `clippy`)

1. **`unsafe_code = "forbid"`** across the entire workspace.
2. **`clippy::unwrap_used = "deny"`** and **`clippy::pedantic = "warn"`** in non-test code (`allow-unwrap-in-tests = true` in `clippy.toml`).
3. **Pure rule crates**: Linter crates (`vetkit-files`, `vetkit-arch`, and future rule packs) MUST NOT call `std::fs` directly — read bytes/metadata from `FileContext` and workspace files via `WorkspaceContext.fs` (`ReadOnlyFs`).
4. **Strict crate layering**:
   - `vetkit-core` depends on ZERO other `vetkit-*` crates.
   - Linter crates depend only on `vetkit-core` (plus optional `vetkit-app` behind `feature = "standalone"` for standalone binaries).
   - `vetkit-app` owns the shared CLI runner; `vetkit-cli` is a thin feature-gated umbrella binary.
5. **Autofix safety**:
   - Classify fixes accurately as `FixSafety::Safe` vs `FixSafety::Unsafe`.
   - Every safe autofix MUST converge to a fixed point (`fix(fix(x)) == fix(x)`).
   - Any non-trivial parser or edit algorithm should include `proptest` invariants and (where bounded) a `#[cfg(kani)]` proof harness.
6. **No brittle regexes**: Always prefer structural AST combinators (`kind`, `pattern`, `has`, `inside`, `all`/`any`/`not`) in YAML rules over `regex:` — reserve `regex:` strictly for matching inside string literals or identifier naming conventions.
7. **File hygiene**: UTF-8 without BOM, LF (`\n`), final trailing newline, no trailing whitespace (except Markdown), no hardcoded machine absolute paths.

---

## 4. How to Add New Rules & Standalone Linters

### Adding a Tier 1 Declarative YAML Rule (Preferred for Structural Multi-Language Patterns)
1. Add or edit a rule file under `rules/<pack>/<lang>.yaml`.
2. If adding a new built-in YAML file, register it in `BUILTIN_RULE_FILES` in `crates/vetkit-yaml/src/lib.rs` so single-binary vendored builds include it automatically.
3. Add inline `ruleid: <id>` and `ok: <id>` fixtures (and optional `.fixed.<ext>` golden file) under `rules/<pack>/tests/`.
4. Run `mise run test-rules` and `mise run vet`.

### Adding a Tier 2 Native Rust Linter Pack (Publishable Standalone + Bundled in `vetkit`)
1. Create `crates/vetkit-<name>/` implementing `vetkit_core::Linter`.
2. Add optional `standalone = ["dep:vetkit-app"]` feature and `[[bin]] name = "vetkit-<name>"` (15-line `src/main.rs`) so it can be published and vendored independently.
3. Wire it as an optional Cargo feature in `crates/vetkit-cli/Cargo.toml` and `crates/vetkit-cli/src/main.rs`.
4. Add unit tests, `proptest` invariants, and layer boundary entries in `vetkit.toml`.
