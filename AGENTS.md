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
   - **Find existing work first.** Search the tracker by outcome, including completed items, and check open PRs and recent merges. When sessions overlap, compare `git worktree list` with `git -C <path> status --short` and `git diff --name-only origin/main...<branch>`. Inspect relevant hunks and shared interfaces. Separate sections of one file can proceed independently.
   - **Make ownership visible.** Reuse the matching item, link your session and record the branch, outcome and affected paths or symbols in one line when starting. Recheck the item and its linked sessions before editing. If two sessions picked the same work, the earlier active claim leads. The other session should take a disjoint part or report the overlap. Check live diffs before taking over a stale claim.
   - **Recheck when scope changes and before pushing.** If another session owns the same behavior or lines, sequence the changes through the tracker and continue independent work. On pause or handoff, leave the branch or PR, verification state and remaining step on the item. Reuse those results when the inputs still match.
2. **Track discovered work automatically**: Whenever you find a bug, tech debt, missing test coverage, or a worthwhile out-of-scope rule/feature during a task, file it with `tracker_create` (`bug`, `task`, `plan`, `decision`, or `idea`) instead of leaving `TODO` comments or letting it vanish in chat.
3. **Keep status & commits linked**: Move items to `in_progress` when starting, update them when finished or blocked (`tracker_update`), link items in chat as `[LIN-123](nimbalyst://LIN-123)`, and include `Closes LIN-123` (or `Refs LIN-123`) in commit messages.
4. **GitHub Issues**: Reserve GitHub Issues for public/external reports; import external GitHub issues into Nimbalyst via `tracker_importer_search` / `tracker_import` when working on them.

## 6. Automatic pull request workflow

For completed changes you own in `guykisel/vetkit`, carry the work through merge by default. Respect any request to pause, keep a draft or work locally. Leave unrelated PRs and other sessions' work alone.

1. Keep each PR focused on one outcome. Fetch `origin/main` and give each independent implementation task its own worktree and fresh branch from that base. Reuse a checkout already dedicated to this session when clean and idle. Otherwise use `git worktree add --no-track -b <branch> <path> origin/main`. Read-only research may share a checkout.
2. Run `mise run verify` and relevant specialized checks. Review the full diff against the fetched base, including new files. Commit through the editor's commit proposal when available. Push the branch normally and create or update its draft PR with scope, tests and limitations. Keep private tracker identifiers out of public text.
3. Record the reviewed head and base SHAs. Watch `gh pr checks <number> --watch` and read comments, reviews and inline threads. Address feedback and reverify changes. Hold for unclear ownership, pending reviews, open feedback or failed checks.
4. Run `mise run finish-pr <number> <head> <base> --merge` when ready. Omit `--merge` for read-only preflight. If main moved, fetch and merge the new base into your branch, review the updated diff, reverify and push normally. Refresh both SHAs and wait for fresh CI. Investigate unexpected head changes before proceeding. Never bypass protections or force-push.
5. Confirm the squash on GitHub, fetch main, fast-forward a clean local main when safe, monitor push CI and record the squash SHA in the tracker. Scheduled Kani proofs are separate.
6. After green push CI, retire only this task's unused worktree and branch. Confirm the squash is on main, the branch still points to the reviewed head and no session uses the checkout. Inspect untracked and ignored files for work to preserve. From another checkout run `git worktree remove <path>` and `git branch -d <branch>`. Preserve active, locked, dirty or uncertain worktrees and report skipped cleanup. Never force removal.

**CI failures.** Inspect the failing step with `gh run view <run> --log-failed`. Reproduce and fix regressions, then verify again. For a confirmed transient infrastructure failure, rerun failed jobs once per commit. If it recurs or the cause is unclear, stop retrying and record the run link and evidence in the tracker.
