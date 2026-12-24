# Incremental analysis and file discovery

Review date 2026-12-23. Revisions in the source links are fixed. The experiment exercised Vetkit locally. The upstream projects were inspected in source only.

**Keep content fingerprints. Test skipping unchanged cache writes first.** Then measure whether excluding entire generated directories during discovery saves enough work to justify changing traversal. A persistent analysis database can wait until repeated workspace queries account for a measured share of runtime.

## Local cache experiment

On Windows with rustc 1.100.1 and Python 3.12.9, build the debug CLI with `mise exec -- cargo build --locked -p vetkit-cli`. The checkout was based on `ec5e6b3` with pending context and corpus changes. These are correctness observations from one local checkout, with no timing claims.

Use a fresh temporary project with the following configuration. Keep the cache in a sibling directory inside the same temporary area.

```toml
[workspace]
vcs = "none"
cache = true
cache_dir = "../cache"

[linters.files]
line_ending = "lf"
```

Run `vetkit check main.py --format agent --shadow` twice and once more with `--no-cache` for each source state. Compare the entire findings arrays. All commands exited successfully under shadow policy.

| Operation | Observed result |
| --- | --- |
| Write `breakpoint()` and a single LF | All three runs reported only `smells/python-breakpoint`. The cache held one entry. |
| Save the cache bytes, set its modification time to a past value, run the identical cached check | The timestamp changed and the serialized bytes were identical. |
| Replace the source with `print(12345)` and LF. Restore its original modification time using Python `os.utime` with nanoseconds | File mode, size (13 bytes) and modification time matched the original. All three runs were clean. |
| Truncate only the temporary cache to a single opening brace and repeat | The CLI recovered, returned no findings and produced a valid cache with one entry. |

The [engine](../crates/vetkit-engine/src/lib.rs) fingerprints loaded bytes before lookup and saves the next cache after analysis. [Cache storage](../crates/vetkit-engine/src/cache.rs) serializes directly to the destination and tolerates unreadable data. A metadata-only shortcut could miss the edit above. The rewrite on an unchanged run is avoidable in this example. Measure the cost of tracking changes against serialization and I/O on larger workspaces.

## Five implementation choices

### Ruff

[Ruff's file key](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/crates/ruff/src/cache.rs#L72-L98) includes modification time, permissions and script mode. Its [persistence path](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/crates/ruff/src/cache.rs#L199-L235) skips unchanged data and writes via a temporary file in the destination directory. See also its [cache comparison test](https://github.com/astral-sh/ruff/blob/c43b2afd786a3169a2dae50238f41932bfa81474/crates/ruff/src/cache.rs#L591-L619).

Prototype change tracking for insertions, changed diagnostics and removals, including the last deleted file. Test two scoped writers and Windows file sharing failures. Atomic replacement protects readers from partial data. Concurrent writers can still lose each other's updates. Preserve cache miss recovery and measure write volume before adding locking.

### rust-analyzer

[The virtual filesystem](https://github.com/rust-lang/rust-analyzer/blob/f7b00e7289dc3bf8fb2674932b902f5429c2246d/crates/vfs/src/lib.rs#L235-L320) suppresses unchanged inputs and combines pending changes. A delete followed by creation of the same path can represent one modification. Its [tests](https://github.com/rust-lang/rust-analyzer/blob/f7b00e7289dc3bf8fb2674932b902f5429c2246d/crates/vfs/src/lib.rs#L438-L492) preserve line endings even when events are combined.

For a future watcher, retain raw byte identity for hygiene diagnostics and spans. Test editor save-by-rename, CRLF-only edits, deletion and recreation, and staged content that differs from disk. Defer a persistent event queue until there is a long-running consumer.

### Salsa

[Durability](https://github.com/salsa-rs/salsa/blob/8f5d1b8e497b34270b1015822430aafa9c5830d1/src/durability.rs#L3-L16) lets queries skip dependency checks when changes affect only less stable inputs than those the query used. It requires accurate input change tracking.

First separate workspace facts by their real inputs. An unrelated source edit could reuse a manifest-only graph. A renamed manifest, target override or changed dependency must invalidate it. Include negative lookups such as a previously missing manifest appearing. Compare each result with a fresh graph. A database and revision lifecycle would add complexity to a one-shot CLI.

### Biome

[The scanner](https://github.com/biomejs/biome/blob/fe187124fb362f8e52a74609199a9f3b736f55ec/crates/biome_service/src/scanner.rs#L13-L35) publishes ignore information before indexing configurations and manifests, then processes remaining and deferred files. Its phases let consumers see updated dependencies.

Test phase ordering in nested engine projects with conflicting targets, an ignored nested project and an unchanged parent manifest. Verify selected paths and effective settings across full and scoped checks. Introduce another traversal only if a demonstrated ordering defect requires one.

### ripgrep

The [ignore walker](https://github.com/BurntSushi/ripgrep/blob/496a9db8afade4e21334133af92fabff15f7cf4e/crates/ignore/src/walk.rs#L1059-L1078) can prune a directory before descending. Its [parallel visitors](https://github.com/BurntSushi/ripgrep/blob/496a9db8afade4e21334133af92fabff15f7cf4e/crates/ignore/src/walk.rs#L1397-L1418) support per-worker state. Vetkit already uses this library. The [current walk](../crates/vetkit-engine/src/lib.rs) applies Vetkit path filters to files and symlinks after traversal and parallelizes file analysis.

Start with exclusions proven to cover every descendant. A directory failing a file include pattern can still contain eligible files. Compare relative path sets, discovery errors and sorted diagnostics on explicit paths, nested ignore files, deep generated folders and symlinks. Count visited entries before changing thread counts. Use the [benchmark protocol](benchmarking.md) for wall time and memory.

## Reuse and tooling

The review used source links and original experiments. Repository license declarations at review time were MIT for [Ruff](https://github.com/astral-sh/ruff), MIT or Apache-2.0 for [rust-analyzer](https://github.com/rust-lang/rust-analyzer), [Salsa](https://github.com/salsa-rs/salsa) and [Biome](https://github.com/biomejs/biome), and MIT or Unlicense for [ripgrep](https://github.com/BurntSushi/ripgrep/blob/master/COPYING). Check the specific crate and notices before reusing code.

Use the [Vetkit research skill](../.agents/skills/vetkit-research/SKILL.md) for follow-ups. The existing GitHub CLI and ast-grep cover pinned source inspection and structural queries. [opensrc](https://github.com/vercel-labs/opensrc) is useful for repeated lookups across package registries. [Hyperfine](https://github.com/sharkdp/hyperfine) offers warmups, per-run preparation and result export. A warmup can populate Vetkit's cache, so control cache state separately from process repetition.

GitHub's [codebase mapping skill](https://github.com/github/awesome-copilot/blob/main/skills/acquire-codebase-knowledge/SKILL.md) suits broad onboarding. Its [autoresearch skill](https://github.com/github/awesome-copilot/blob/main/skills/autoresearch/SKILL.md) offers a useful experiment log but prescribes committing every attempt. Keep Vetkit's existing commit workflow.
