# Incremental analysis and file discovery

Review date 2026-12-23. Revisions in the source links are fixed. The experiment exercised Lintpile locally. The upstream projects were inspected in source only.

**Keep content fingerprints. Test skipping unchanged cache writes first.** Then measure whether excluding entire generated directories during discovery saves enough work to justify changing traversal. A persistent analysis database can wait until repeated workspace queries account for a measured share of runtime.

## Native analysis identity

The first cache-enabled check in a process streams the executable through BLAKE3. The [analysis key](../crates/lintpile-engine/src/cache.rs) combines that digest with configuration, linter names and provider keys. Unchanged bytes can reuse results after a timestamp change. If the image cannot be read, the process skips both cache lookup and persistence. Uncached checks, staged checks and fixes do not need an executable digest.

[Two builds of the same native pack](https://github.com/guykisel/lintpile/issues/614) had different behavior but the same version, path, length and restored modification time. A manually bumped cache generation or a Git revision alone would miss uncommitted rebuilds like these. Hashing costs one full executable read per cache-using process and can invalidate results for unrelated binary changes. Linux reads `/proc/self/exe`; elsewhere the installation must keep the running executable at its reported path until the first cached check. External inputs such as local rules still need their own provider keys.

For a cached CLI check, [rule loading](../crates/lintpile-runner/src/lib.rs) can overlap that read on an existing Rayon worker. The read finishes before setup returns, even on a rule error. The engine uses the same process-wide result when called directly. The CLI does not start this work for `--no-cache`, disabled caching, staged checks or fixes.

For an editor launching a new process per save, compare `lintpile check --no-cache path/to/file` against a primed check of the same selection. A hit still needs executable and source fingerprints and disk cache I/O. On [small synthetic inputs](https://github.com/guykisel/lintpile/issues/639), rechecking a single file could be faster. Don't extrapolate that to an expensive rule or a whole project. Compare findings and measure untraced wall time from process launch, not just engine time: startup work now precedes the engine timer. Use [a trace](benchmarking.md) to inspect `lintpile::executable_prefetch` separately.

## Reuse Python calls between checks

The identifier and state-key checks share one Python call projection per distinct script text and configured API list during a scan. A catalog check uses only direct statements. A state inventory also needs nested writers and local binding sites. Neither reuses the other's verdict. JavaScript is not cached here.

To reuse these observations across processes, set this in a project with a trusted, local cache:

```toml
[workspace]
cache = true
cache_script_calls = true
```

The second switch defaults to false. Try it when many unchanged Python scripts supply catalog calls or state keys on each edit. Compare primed and one-edit checks with just this switch off. Tiny inputs and cold runs may not benefit. A `lintpile::script_projection` trace span marks extraction, not a hit. File cache counters do not count these observations.

- The existing cache file stores positions and API slots, not script text. Only the current scan's requested Python projections are eligible for the next run: at most 256 keys and 16,384 calls. If the inner JSON exceeds 2 MiB the engine omits it. A narrow check can evict unrelated observations. This is not a history.
- Changing a script, the ordered vocabulary for that file, project root or executable invalidates reuse. A new rule can reuse a projection if its APIs are already covered. Each run still reads the selected sources and companions and recomputes membership, bindings to current file locations, writer inventories and diagnostics.
- Staged checks, fixes, `--no-cache` and `cache = false` bypass disk reuse. Keep the cache outside untrusted inputs. The checksum detects accidental damage, not a malicious writer. Delete the cache or use `--no-cache` if its integrity is in doubt.

See the [release comparison](https://github.com/guykisel/lintpile/issues/1494#issuecomment-8274593557) for the workload and the [production change](https://github.com/guykisel/lintpile/issues/1497) for results with the bounded cache.

## Reuse Unreal header imports between checks

To skip repeated decoding of large name and import tables, set `cache_package_imports = true` under `[workspace]` with `cache = true`. This is independent of Python caching and off by default. **Imported package names can reveal project content.** Use a trusted local cache. Staged checks, fixes, `--no-cache` and disabled caching neither consume nor refresh it. The checksum detects accidental damage, not malicious changes.

- If all package rules are off (including their individual switches), the Unreal pack skips header processing entirely. Other checks may still read the same files. An explicit package graph query is independent of rule settings.
- For active checks on selected assets and unchanged graph companions, Lintpile still reads and hashes the exact bounded prefix. A changed prefix, executable or project root prevents reuse. A `lintpile::package_imports` trace span marks an extraction, including failed attempts. Compare primed runs with this switch on and off: small files and cold scans may not repay the extra work.
- Only complete observations qualify: imported package names and an object redirector flag, not the raw header or full name table. Missing and incomplete inputs still go through normal coverage checks. Import budgets, package mounts, graph membership and cycle witnesses use the current inventory and policy. Serialized imports are not evidence of inclusion in a cook.
- The next generation includes only requested prefixes. If it exceeds 1,024 distinct prefixes, 32,768 names across their import sets, 1 MiB of name bytes or 2 MiB of inner JSON, the engine omits the entire package projection. This affects reuse, never the analysis result.

## Local cache experiment

On Windows with rustc 1.100.1 and Python 3.12.9, build the debug CLI with `mise exec -- cargo build --locked -p lintpile-cli`. The checkout was based on `ec5e6b3` with pending context and corpus changes. These are correctness observations from one local checkout, with no timing claims.

Use a fresh temporary project with the following configuration. Keep the cache in a sibling directory inside the same temporary area.

```toml
[workspace]
vcs = "none"
cache = true
cache_dir = "../cache"

[linters.files]
line_ending = "lf"
```

Run `lintpile check main.py --format agent --shadow` twice and once more with `--no-cache` for each source state. Compare the entire findings arrays. All commands exited successfully under shadow policy.

| Operation | Observed result |
| --- | --- |
| Write `breakpoint()` and a single LF | All three runs reported only `smells/python-breakpoint`. The cache held one entry. |
| Save the cache bytes, set its modification time to a past value, run the identical cached check | The timestamp changed and the serialized bytes were identical. |
| Replace the source with `print(12345)` and LF. Restore its original modification time using Python `os.utime` with nanoseconds | File mode, size (13 bytes) and modification time matched the original. All three runs were clean. |
| Truncate only the temporary cache to a single opening brace and repeat | The CLI recovered, returned no findings and produced a valid cache with one entry. |

The [engine](../crates/lintpile-engine/src/lib.rs) fingerprints loaded bytes before lookup and saves the next cache after analysis. [Cache storage](../crates/lintpile-engine/src/cache.rs) serializes directly to the destination and tolerates unreadable data. A metadata-only shortcut could miss the edit above. The rewrite on an unchanged run is avoidable in this example. Measure the cost of tracking changes against serialization and I/O on larger workspaces.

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

The [ignore walker](https://github.com/BurntSushi/ripgrep/blob/496a9db8afade4e21334133af92fabff15f7cf4e/crates/ignore/src/walk.rs#L1059-L1078) can prune a directory before descending. Its [parallel visitors](https://github.com/BurntSushi/ripgrep/blob/496a9db8afade4e21334133af92fabff15f7cf4e/crates/ignore/src/walk.rs#L1397-L1418) support per-worker state. Lintpile already uses this library. The [current walk](../crates/lintpile-engine/src/lib.rs) applies Lintpile path filters to files and symlinks after traversal and parallelizes file analysis.

Start with exclusions proven to cover every descendant. A directory failing a file include pattern can still contain eligible files. Compare relative path sets, discovery errors and sorted diagnostics on explicit paths, nested ignore files, deep generated folders and symlinks. Count visited entries before changing thread counts. Use the [benchmark protocol](benchmarking.md) for wall time and memory.

## Reuse and tooling

The review used source links and original experiments. Repository license declarations at review time were MIT for [Ruff](https://github.com/astral-sh/ruff), MIT or Apache-2.0 for [rust-analyzer](https://github.com/rust-lang/rust-analyzer), [Salsa](https://github.com/salsa-rs/salsa) and [Biome](https://github.com/biomejs/biome), and MIT or Unlicense for [ripgrep](https://github.com/BurntSushi/ripgrep/blob/master/COPYING). Check the specific crate and notices before reusing code.

The existing GitHub CLI and ast-grep cover pinned source inspection and structural queries. [opensrc](https://github.com/vercel-labs/opensrc) is useful for repeated lookups across package registries. [Hyperfine](https://github.com/sharkdp/hyperfine) offers warmups, per-run preparation and result export. A warmup can populate Lintpile's cache, so control cache state separately from process repetition.

Record the revision, commands, measurements and decision for each experiment.
