# Linter Prior Art, Testing & Formal Verification Strategy

This document captures key architectural lessons from modern static analysis tools (**Ruff**, **Oxlint**, **Biome**, **ast-grep**, **Semgrep**, **Clippy**) and maps them directly onto **`lintpile`**'s design, testing pyramid, performance tracing, and formal verification strategy.

---

> **Design reference.** The [quality checklist](quality-standards.md) defines current gates. The [roadmap](roadmap.md) separates implemented checks from future work.

For a comparison of ESLint and Ruff with local controls, see the [transfer probe](rule-transfer.md). Choose [independent evidence](rule-validation.md#independent-validation-sources) for the particular claim rather than using another analyzer as a universal reference.

## 1. Prior Art Synthesis

| Tool | Standout Architectural Ideas | What `lintpile` Adopts |
|---|---|---|
| **Ruff** (Astral) | Single-pass shared AST traversal; `rayon` file parallelism; **bounded multi-pass autofix convergence loop** (detects fix oscillation/non-convergence); `Safe` vs `Unsafe` fix applicability; hierarchical cascading config; **`ruff_ecosystem`** CI runner testing PRs against real OSS repos; `insta` snapshots. | Multi-pass bounded autofix convergence (max passes + oscillation guard); `FixSafety::Safe`/`Unsafe`; `insta` snapshot suite; `lintpile` **corpus harness** for GitHub repos & Unreal Lyra. |
| **Oxc / Oxlint** | Arena-allocated ASTs; zero-copy parsing; clean separation of linting vs formatting; conformance + wall-clock benchmark suite. | Keep linting distinct from full code formatting; measure per-phase & per-rule wall-clock latency via performance traces. |
| **Biome** | [Green tokens](https://github.com/biomejs/biome/blob/9d40061188820ff128565f6cddddd88249a17b51/crates/biome_rowan/src/green/token.rs#L119-L156) retain token text with leading and trailing trivia (such as whitespace and comments). | Tree-sitter nodes point into the original source. [Preserve gaps between leaves](research-landscape-and-theory.md#22-trees-concrete-syntax-trees--structural-matching) by editing that buffer rather than concatenating token text. |
| **ast-grep** | Declarative YAML structural rules (`pattern`, `kind`, `all`/`any`/`not`, `inside`/`has`/`follows`), metavariable constraints, syntax-aware `fix` templates. | Embedded directly as **`lintpile-smells`** (`ast-grep-core` + `ast-grep-config` + `ast-grep-language`) extended with `lintpile:` safety & hint blocks. |
| **Semgrep** | **Inline rule test annotations** (`// ruleid: <id>` and `// ok: <id>`) + `.fixed` golden files for Test-Driven Rule Development (TDRD); clear separation between syntactic matching and guidance. | First-class **`lintpile test-rules`** runner supporting `ruleid:` / `ok:` annotations and `.fixed` verification for both YAML and Rust rules. |
| **Clippy / rustc** | Stable lint categories & groups; machine-applicable vs maybe-incorrect fixes; structured `help:` notes alongside diagnostics. | Every `Diagnostic` supports both typed `Fix`es and structured `Hint` remediation steps (human + AI-agent friendly). |

---

## 2. Filesystem Metadata Without Breaking Rule Purity

Rules like `lintpile-files`, `lintpile-arch`, and Unreal asset/plugin checks genuinely need **filesystem metadata and cross-file lookups** (e.g., executable bits on non-scripts, broken/escaping symlinks, oversized assets outside Git LFS/P4 typemap, `.uplugin` next to `Source/`, `.uasset` import resolution).

**Best practice**: Keep rules pure and deterministic by injecting read-only abstractions rather than letting rules call `std::fs::*` directly:

```mermaid
flowchart LR
    FS["Disk / VCS / MockFs (Tests)"] --> Engine["lintpile-engine"]
    Engine -->|"FileContext { bytes, text, meta: FileMetadata }"| FileRule["Per-File Rules"]
    Engine -->|"WorkspaceContext { files, fs: &dyn ReadOnlyFs }"| WsRule["Workspace / Graph Rules"]
    FileRule --> Diag["Vec<Diagnostic> (Fix + Hint)"]
    WsRule --> Diag
    Diag --> Fixer["Bounded Convergence Autofixer + VcsProvider::prepare_for_edit"]
```

- **`FileMetadata`** (captured once during walk): `size`, `is_symlink`, `symlink_target`, `is_readonly`, `is_executable` (Unix mode), `modified_unix_secs`.
- **`ReadOnlyFs` trait** on `WorkspaceContext`: `exists(rel)`, `metadata(rel)`, `read_bytes(rel)`, `read_dir(rel)` — backed by OS filesystem in production and an in-memory `MockFs` in unit/property tests.

---

## 3. Testing, Validation & Formal Verification Pyramid

For a linter framework, two bugs are catastrophic: **panicking on unexpected files** and **corrupting user source code during `--fix`**. Our validation pyramid addresses both from day 1:

### Layer 1 — Inline Rule Tests (`ruleid:` / `ok:` + `.fixed`)
- Borrowed from Semgrep: declarative rules should have fixture files annotated with `// ruleid: <rule-id>` (guards against false negatives) and `// ok: <rule-id>` (guards against false positives), plus optional `.fixed` files asserting exact autofix output.

### Layer 2 — Snapshot Testing (`insta`)
- Snapshot terminal diagnostic output, SARIF 2.1.0 JSON, and multi-edit diffs (`cargo insta review`).

### Layer 3 — Property-Based Testing (`proptest`) & Fuzzing
Enforce universal invariants across arbitrary inputs:
1. **No-panic**: arbitrary bytes / malformed UTF-8 / truncated binaries never panic any parser or linter.
2. **Span validity**: every emitted `Span` and `TextEdit` satisfies `start <= end <= file.len()` (and UTF-8 char boundaries for text edits).
3. **Autofix idempotence & convergence**: applying safe fixes reaches a fixed point within `MAX_FIX_PASSES`, and running `fix(fix(x)) == fix(x)`.
4. **Edit resolver safety**: arbitrary overlapping or unsorted `TextEdit` sets never overlap after resolution and never panic when spliced.

### Layer 4 — Formal Verification (`Kani` Model Checker)
Where formal verification genuinely pays off in a Rust linter (high leverage, bounded state space, zero false comfort):
- **`lintpile-engine` edit conflict resolver & splice engine**: Prove mathematically with `#[cfg(kani)]` harnesses (via AWS Kani / CBMC) that for *all* bounded sets of arbitrary `(start, end)` edits:
  - Selected edits are strictly non-overlapping and sorted.
  - Splicing in reverse order never panics, never overflows, and preserves output length invariants.
- **`lintpile-core::LineIndex`**: Prove `line_col` never panics for any offset `0..=usize::MAX` and always returns `line >= 1, column >= 1`.
- **Binary parser proof targets (`lintpile-unreal-asset`)**: Prove binary header/offset/count arithmetic (`FPackageFileSummary`, `NameMap`, `ImportMap`) is immune to integer overflow and out-of-bounds panics on untrusted `.uasset` bytes.
- *Platform note*: Kani runs natively on Linux/macOS/WSL2 and in GitHub Actions Linux CI; harnesses live under `#[cfg(kani)]` so Windows `cargo test` compiles cleanly without requiring Kani locally.

### Layer 5 — Mutation Testing (`cargo-mutants`)
- Periodically verify that unit & property tests actually catch injected bugs in rule logic rather than merely executing lines.

### Layer 6 — Ecosystem / Corpus Regression Harness (GitHub Repos + Unreal Lyra)
- Inspired by `ruff_ecosystem`: maintain a `corpus/manifest.toml` pointing to pinned commits of real-world OSS repos (e.g., `ripgrep`, `ruff`, plus local paths to **Unreal Lyra** / Unreal sample projects).
- The [current runner](../crates/lintpile-app/src/corpus.rs) records dry-run convergence, counts and elapsed time. Planned extensions include the following.
  - Zero crashes / panics across tens of thousands of real files.
  - Diagnostic count & fingerprint diffs between commits (instant false-positive detection).
  - Autofix dry-run convergence & post-fix parse validity (re-parse with `tree-sitter` after `--fix` to ensure zero newly introduced syntax errors!).
  - End-to-end wall-clock & per-rule latency regression tracking.

---

## 4. Performance tracing goals

The [benchmark guide](benchmarking.md) documents current measurement limits. Individual rule aggregation and overhead budgets are proposed improvements.

1. **Perfetto / Chrome Trace Export (`--trace-perf trace.json`)**: Powered by `tracing-chrome`. Records multi-threaded `rayon` worker spans (`discover`, `file_load`, `ast_parse`, `linter::files`, `linter::yaml`, `rule::<id>`, `autofix`) into Chrome Trace Event JSON — drop directly into [ui.perfetto.dev](https://ui.perfetto.dev/) for interactive flamecharts.
2. **Per-Rule Latency Stats (`--stats` & JSONL telemetry)**: Track total duration, invocation count, and slowest files per linter/rule so hot spots surface immediately.
3. **Optional Tracy Profiler feature** (future, behind `--features tracy`): Live frame/span profiling familiar to Unreal/game-engine teams.

---

## 5. Local Hooks (`hk`) vs Downstream `pre-commit`

- **Inside `lintpile` itself**: Use **`hk`** (Rust-native, parallel, check + fix modes, pairs cleanly with `mise`) for fast local git hooks.
- **For downstream repositories**: Keep `.pre-commit-hooks.yaml` at the repo root so teams already using Python `pre-commit` can point at `lintpile` without changing their hook manager.
