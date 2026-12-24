# AGENTS.md — vetkit

`vetkit` is an **agent-first, vendoring-friendly** Rust monorepo for an extensible static analysis and linting framework combining Tier 1 declarative YAML structural rules (`ast-grep` / `tree-sitter` in `rules/` and `crates/vetkit-yaml`) with Tier 2 native Rust rule packs (`crates/vetkit-files`, `crates/vetkit-arch`, and the experimental Unreal pack).

---

## 1. Fast Verification Loops (Always Run via `mise`)

Prefer Python 3.11+ and the standard library for cross-platform repository utilities. Keep platform-specific wrappers small. See the [corpus guide](docs/benchmarking.md) for sample setup and text checks.

Use `mise run verify` for the full loop below. In restricted Windows shells where mise fails creating state at the drive root, substitute `.\scripts\mise-sandbox.cmd` for `mise` (for example, `.\scripts\mise-sandbox.cmd run quick`). This uses preinstalled tools and disables sccache for that command.

Development utility versions and the checkout-local Cargo target (`CARGO_TARGET_DIR`) are set in `mise.toml`. Always execute commands through `mise`:

- **Typecheck**: `mise run check` (`cargo check --workspace --all-targets`)
- **Unit + Property (`proptest`) + Snapshot (`insta`) Tests**: `mise run test` (`cargo nextest run --workspace`)
- **Inline Rule Fixture Tests (`ruleid:` / `ok:` / `.fixed`)**: `mise run test-rules`
- **Format + Clippy + Dependency Audit**: `mise run lint` (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo deny check`)
- **Self-Check (Dogfooding)**: `mise run vet` (runs `vetkit-files`, `vetkit-yaml`, `vetkit-arch` and `vetkit-unreal` without the cache against this repository)
- **Agent-Structured Self-Check**: `mise exec -- cargo run --quiet -p vetkit-cli -- check --no-cache --format agent`
- **Corpus Regression Check**: `mise run corpus` (or `--only ripgrep` / set `VETKIT_LYRA_DIR` for Unreal Lyra)
- **Regenerate Config JSON Schema** (after any `VetkitConfig` change): `mise run schema`

After any code or rule change, verify **`mise run test`**, **`mise run test-rules`**, **`mise run lint`**, and **`mise run vet`** all exit `0`.

---

After configuration changes, run `mise run schema` and `mise run schema-check`. For packaging or feature changes also run `mise run features`. The [roadmap](docs/roadmap.md) tracks remaining validation work.

## 2. Agent-First Commands for Debugging & Performance Profiling

- **Structured diagnostics**: `vetkit check --no-cache --format agent` emits structured JSON (`vetkit.agent.v2`) with optional spans, source snippets, `fix.safety`, structured `hint.steps`, and `recommended_next_command`. Read findings, source coverage and enforcement separately. Use `--require-source` to block skipped oversized source.
- **Inspect any rule**: `vetkit explain <rule_id> --format json`
- **List all rules**: `vetkit rules --format json`
- **Autonomous performance profiling**:
  1. Capture trace: `vetkit --trace-perf perf.json check`
  2. Summarize bottlenecks as JSON: `vetkit trace-summary perf.json --format json`
  3. Use `check --stats` for slow files. Inspect per-span `p95_ms` / `max_ms` / `total_ms` without needing a GUI.

---

## 3. Architectural invariants

Review [layer boundaries](docs/architecture.md) manually for optional, renamed and target-specific dependencies. Use [quality standards](docs/quality-standards.md) for acceptance checks.

1. **`unsafe_code = "forbid"`** across the entire workspace.
2. **`clippy::unwrap_used = "deny"`** and **`clippy::pedantic = "warn"`** in non-test code (`allow-unwrap-in-tests = true` in `clippy.toml`).
3. **Pure rule crates**: Linter crates (`vetkit-files`, `vetkit-arch`, and future rule packs) MUST NOT call `std::fs` directly — read bytes/metadata from `FileContext` and workspace files via `WorkspaceContext.fs` (`ReadOnlyFs`).
4. **Strict crate layering**:
   - `vetkit-core` depends on ZERO other `vetkit-*` crates.
   - Linter crates depend only on `vetkit-core` (plus optional `vetkit-app` behind `feature = "standalone"` for standalone binaries).
   - `vetkit-app` owns the shared CLI runner; `vetkit-cli` is a thin feature-gated umbrella binary.
5. **Autofix safety**:
   - Keep local checks read-only. Verify the initial bytes, a golden result, reparse validity for supported syntax and a second run. Include behavior-sensitive examples such as operator precedence and multiline strings. A refused fix must leave that file intact.
   - Reproduce CLI defects in temporary projects. Assert exit status, diagnostics and bytes on disk. Compare warm and uncached checks for rule-loading changes.
   - Classify fixes accurately as `FixSafety::Safe` vs `FixSafety::Unsafe`.
   - Every safe autofix MUST converge to a fixed point (`fix(fix(x)) == fix(x)`).
   - Any non-trivial parser or edit algorithm should include `proptest` invariants and (where bounded) a `#[cfg(kani)]` proof harness.
6. **No brittle regexes**: Always prefer structural AST combinators (`kind`, `pattern`, `has`, `inside`, `all`/`any`/`not`) in YAML rules over `regex:` — reserve `regex:` strictly for matching inside string literals or identifier naming conventions.
7. **File hygiene**: UTF-8 without BOM, LF (`\n`), final trailing newline, no trailing whitespace (except Markdown), no hardcoded machine absolute paths.

---

## 4. How to Add New Rules & Standalone Linters

### Adding a Tier 1 Declarative YAML Rule (Preferred for Structural Multi-Language Patterns)
1. Follow the [rule authoring guide](docs/rule-authoring.md). Add or edit a rule file under `rules/<pack>/<lang>.yaml`.
2. If adding a new built-in YAML file, register it in `BUILTIN_RULE_FILES` in `crates/vetkit-yaml/src/lib.rs` so single-binary vendored builds include it automatically.
3. Add inline `ruleid: <id>` and `ok: <id>` fixtures (and optional `.fixed.<ext>` golden file) under `rules/<pack>/tests/`.
4. Run `mise run test-rules` and `mise run vet`.

### Adding a Tier 2 Native Rust Linter Pack (Publishable Standalone + Bundled in `vetkit`)
1. Create `crates/vetkit-<name>/` implementing `vetkit_core::Linter`.
2. Add optional `standalone = ["dep:vetkit-app"]` feature and `[[bin]] name = "vetkit-<name>"` (15-line `src/main.rs`) for a standalone workspace build. Review [publication prerequisites](docs/vendoring-and-distribution.md) separately.
3. Wire it as an optional Cargo feature in `crates/vetkit-cli/Cargo.toml` and `crates/vetkit-cli/src/main.rs`.
4. Add unit tests, `proptest` invariants, and layer boundary entries in `vetkit.toml`.

---

## 5. Issue Tracking Workflow (Nimbalyst Tracker — `LIN-*`)

Use Nimbalyst's built-in tracker (`LIN-*`) as the primary engineering queue for bugs, tasks, plans, and architecture decisions:

1. **Before starting multi-step work**: Call `tracker_ready` (to see prioritized unblocked items) and `work_radar` (to check recent activity across parallel agent sessions and avoid colliding on the same item).
2. **Track discovered work automatically**: Whenever you find a bug, tech debt, missing test coverage, or a worthwhile out-of-scope rule/feature during a task, file it with `tracker_create` (`bug`, `task`, `plan`, `decision`, or `idea`) instead of leaving `TODO` comments or letting it vanish in chat.
3. **Keep status & commits linked**: Move items to `in_progress` when starting, update them when finished or blocked (`tracker_update`), link items in chat as `[LIN-123](nimbalyst://LIN-123)`, and include `Closes LIN-123` (or `Refs LIN-123`) in commit messages.
4. **GitHub Issues**: Reserve GitHub Issues for public/external reports; import external GitHub issues into Nimbalyst via `tracker_importer_search` / `tracker_import` when working on them.

## 6. Automatic pull request workflow

For completed changes you own in `guykisel/vetkit`, carry the work through merge by default. Respect any request to pause, keep a draft or work locally. Leave unrelated PRs and other sessions' work alone.

1. Fetch `origin/main`. Start a focused branch from it in the session worktree. After a squash, start the next branch from the new main. Preserve dirty checkouts and divergent local branches.
2. Run `mise run verify` and relevant specialized checks. Review the full diff against the fetched base, including new files. Commit through the editor's commit proposal when available. Push the branch normally and create or update its draft PR with scope, tests and limitations. Keep private tracker identifiers out of public text.
3. Record the full reviewed head and base SHAs. Watch checks with `gh pr checks <number> --watch`. Read PR comments, reviews and inline threads. Address actionable feedback and repeat verification after changes. Hold when ownership is unclear, CI fails, feedback remains open, or another review is requested.
4. Run `mise run finish-pr <number> <head> <base> --merge` automatically once ready. Omit `--merge` for read-only preflight. The helper checks the current branch, author, review state and CI, marks a draft ready and pins the squash to the reviewed head. GitHub can change between checks. On stale state, re-inspect and verify before retrying. Never bypass protections, force-push or silently discard work.
5. Confirm the remote merge, fetch main, fast-forward a clean local main when safe and monitor push CI. Record the squash SHA in the tracker. Leave active worktrees intact. Scheduled Kani proofs are separate from PR CI.
