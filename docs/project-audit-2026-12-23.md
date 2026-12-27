# Lintpile project audit

23 December 2026 · Windows · Rust 1.100.1 · working tree based on `4307802`, including the in-progress Unreal pack and local hook changes

> **Historical snapshot.** The recommendations below apply to the audited tree. For current commands and safeguards, see the [CLI guide](cli.md) and [verification table](quality-standards.md).

**Use Lintpile for advisory checks today. Keep automatic writes off.** The default fixer produced invalid code in three languages. A staged check, a cached check and a baseline comparison each missed a new error in separate reproductions. These affect the commands most likely to be run unattended.

Until the fixes below land, use a full `mise exec -- cargo run --quiet --locked -p lintpile-cli -- check --no-cache --format agent` on a clean checkout for review. Use `fix --dry-run` only to count proposed edits. It does not show a diff. Avoid installing the current write-enabled hook or following the agent's unqualified fix suggestion.

## What passed and what it establishes

The audit covered the [roadmap](research-landscape-and-theory.md), [prior art](prior-art-and-best-practices.md), [distribution guide](vendoring-and-distribution.md), [README](../README.md), project instructions, all 11 workspace crates, rule packs, configuration, hooks and CI. Reproduction cases ran in separate temporary projects using the locally built CLI. No project source was autofixed.

| Check | Result before adding this report |
|---|---|
| `mise run check`, `test`, `test-rules`, `lint`, `vet` | Passed. 38 nextest tests, 10 fixtures, 46 assertions, two golden outputs. Formatting, Clippy and cargo-deny passed. |
| Locked builds and tooling | All features and targets checked. The files + arch subset checked. Generated schema matched the checked-in bytes. Machete found no unused dependencies. Actionlint, Taplo and typos reported no errors. Doc tests collected zero cases. |
| Rule inventory | 68 unique registered IDs, including 26 declarative rules. Counting annotations outside golden files, 25 have a positive case and 17 have a negative case. The Rust unimplemented macro rule has neither. |
| Self-check | 74 files, eight suppressed findings, zero reported with or without cache. One warm run took 74 ms and one uncached run 147 ms. Both reported 522,823 bytes read. |
| [Corpus](../corpus/manifest.toml) | Self passed. A separate checkout of [ripgrep 14.1.1](https://github.com/BurntSushi/ripgrep/tree/4649aa9700619f94cf9c66876e9549d83420e16c) yielded 71 findings across 213 files in 754 ms. All 12 fixable files converged in memory. Lyra was unavailable. |

These are single debug-build observations. The ripgrep results comprise 12 errors, 50 warnings and nine hints under Lintpile's own policy. Review a sample per rule before using those counts to assess precision. Linux CI, Kani, a full mutation run, Perforce, Lore, a clean offline release and real Unreal assets remain unverified here.

## Release blockers

### 1. Default fixes can corrupt source

Each case below used `fix` without the unsafe flag. The CLI reported success. Python's parser and the Rust compiler independently rejected the first two outputs.

| Original | Output or effect | Rule source |
|---|---|---|
| `x = breakpoint()` | `x = pass` | [Python](../crates/lintpile-smells/src/patterns/python-smells.yaml) |
| `let pair = dbg!(1, 2);` | `let pair = 1, 2;` | [Rust](../crates/lintpile-smells/src/patterns/rust-smells.yaml) |
| `2 * dbg!(1 + 2)` | `2 * 1 + 2` evaluates to 4 instead of 6 | [Rust](../crates/lintpile-smells/src/patterns/rust-smells.yaml) |
| `if (active) debugger; else go();` | The required consequent disappeared, leaving an invalid branch | [TypeScript](../crates/lintpile-smells/src/patterns/ts-smells.yaml) |
| Two spaces before a newline inside a Python triple-quoted string | Both characters disappeared from the string value | [File hygiene](../crates/lintpile-files/src/lib.rs) |

Disable those structural rewrites until they handle the matched context. Merely labeling invalid edits unsafe still exposes them to opt-in users. Treat whitespace edits inside literals or unknown formats conservatively. Even a standalone debugger call can evaluate arguments or invoke a custom hook. Follow [Ruff's applicability model](https://docs.astral.sh/ruff/linter/#fix-safety) when deciding which behavior changes require explicit opt-in.

The [convergence loop](../crates/lintpile-engine/src/autofix.rs) also flattens multi-edit fixes before resolving conflicts. The [writer](../crates/lintpile-engine/src/lib.rs) checks only whether bytes changed. Two custom safe rules swapping `report(1)` and `other(1)` produced an oscillation warning, wrote an intermediate state, and returned success. A second invocation reversed the file.

**Acceptance criteria**

- Preserve each fix as an atomic edit group. Reject conflicts, invalid UTF-8 boundaries and incomplete groups. Require convergence before checkout or write. A cycle or exhausted pass budget must leave the original intact and return a nonzero result.
- Reparse previously valid files using the same language selection, then run a second pass and compare bytes. Include semantic assertions for precedence, side effects and literal values. A successful parse alone misses two examples above.
- Verify that the source still matches the analyzed bytes before replacing it. Preserve permissions, use a same-directory temporary file, and skip symlink writes by default. The present read path follows links and exempts them from the size cutoff. Exercise interrupted writes and concurrent edits on Windows and Linux.
- Keep [hk](../hk.pkl) in check-only mode for Lintpile until these cases pass. Scope the [agent recommendation](../crates/lintpile-output/src/lib.rs) to the same binary, config and paths. A bare `lintpile fix` after a single-file check can edit unrelated files. The [fix command](../crates/lintpile-app/src/lib.rs) also omits the configured baseline.

### 2. A warm cache can hide an error after a rule edit

With all policy categories enabled, check a Python file containing `report(1)` against a local rule matching a different call. Change only the YAML pattern to match `report($A)`. The second check reused the clean result and exited 0. Adding `--no-cache` reported the error and exited 1.

The [cache](../crates/lintpile-engine/src/cache.rs) checks the package version, schema, [serialized configuration](../crates/lintpile-core/src/config.rs), path, bytes and selected metadata. Rule directory names survive serialization, their contents do not. Different feature sets and standalone binaries can also share a cache namespace.

**Acceptance criteria** — Fingerprint the effective rule definitions after overrides, enabled packs, build identity and relevant parser versions. Test edits, deletions, overrides and switching binaries against uncached output including exit status. Preserve untouched entries across scoped runs. The current run replaces the whole cache with only the paths visited.

### 3. A staged check reads different bytes from the commit

In a fresh Git repository, stage a Python file containing a breakpoint, then replace the working copy with `pass` without staging again. Git still showed the breakpoint in the index. `check --staged --no-cache` scanned one file and returned clean. Explicit paths alongside a VCS flag were also ignored, which can expand the scope of a fix.

The [Git adapter](../crates/lintpile-vcs/src/lib.rs) selects names from the index. [Discovery and analysis](../crates/lintpile-engine/src/lib.rs) read the working tree. Use a snapshot-backed filesystem for file bytes, workspace reads and report snippets. Read [index blobs](https://git-scm.com/docs/gitrevisions) and parse [NUL-delimited Git output](https://git-scm.com/docs/git-status) for renames and unusual paths. Intersect scopes or reject the combination. Refuse ambiguous staged writes until partial staging is covered.

Workspace analysis has a related limitation. A two-file Unity assembly cycle was detected with both manifests present and missed when only one was selected. Build the graph from the complete workspace, then filter findings by changed participants. Until then, label partial results explicitly and keep the full CI scan.

For Perforce, test tagged output and depot-to-local mapping against [p4 where](https://help.perforce.com/helix-core/server-apps/cmdref/current/content/CmdRef/p4_where.html). For Lore, capture fixtures with spaces in filenames before relying on the current last-whitespace-token parser. These are source review findings.

## Reliability gaps to close next

| Reproduced behavior | Cause and regression test |
|---|---|
| Baselining one breakpoint and adding an identical second one suppressed both. | The [baseline](../crates/lintpile-core/src/baseline.rs) uses a set. Version the format, count occurrences per stable fingerprint and consume matches once. Moving an existing line should stay quiet, adding a duplicate should surface one finding. Test [SARIF alert identity](https://docs.github.com/en/code-security/reference/code-scanning/sarif-files/sarif-support) separately. |
| A suppression directive inside a Python string hid a real diagnostic. | [Suppression parsing](../crates/lintpile-core/src/suppression.rs) searches whole lines. Parse comment tokens where possible and define a restricted fallback for unsupported languages. Test strings, comments, unused suppressions and workspace findings. |
| A malformed confidence value activated an Unreal-gated Python rule in a project with no Unreal target. | The [YAML loader](../crates/lintpile-smells/src/lib.rs) defaults the entire metadata envelope on a deserialization error. Return a configuration error with file, rule and field. Reject duplicate IDs within a layer and document intentional local overrides. |
| A misspelled policy key was silently ignored. Two parents extending a common base were rejected as a cycle. | Validate unknown keys and version expressions. In [config loading](../crates/lintpile-core/src/config.rs), distinguish the active recursion stack from memoized parents and normalize paths. Test diamonds, aliases and true cycles. |
| A space between `expect` and its opening parenthesis suppressed the TypeScript tautology finding. | The [literal trigger](../crates/lintpile-smells/src/patterns/ts-smells.yaml) requires adjacent punctuation. Use necessary tokens only. Differentially compare matching with prefilters on and off over whitespace and comment variants. |
| A nonexistent explicit file and a missing fixture directory both returned success with zero work. | Surface explicit input errors and report skipped or unreadable paths. Reject empty suites in CI. Keep a genuinely empty Git diff successful. [Discovery](../crates/lintpile-engine/src/lib.rs) and [fixture runner](../crates/lintpile-engine/src/rule_tests.rs) need separate tests. |

The project already has a useful split between severity, confidence and category. An error in the smell category can legitimately exit 0 under default policy. Include the effective gate result and reason in agent output so automation can distinguish advisory findings, incomplete scans and blocking failures. Snapshot stable fields separately from elapsed time.

## Development setup and distribution

### Make a fresh checkout reproducible

- [mise configuration](../mise.toml) floats on stable and latest. The [Rust override](../rust-toolchain.toml) also tracks stable. The Rust target in [Lintpile configuration](../lintpile.toml) controls rule selection. Pin the release toolchain, declare the supported Rust floor, and use a separate floating compatibility job. Adopt a cross-platform [mise lockfile](https://mise.jdx.dev/dev-tools/mise-lock.html) or explicit versions for required tools. Provide a home-directory fallback for the Windows-specific build path and isolate target directories per checkout.
- Only sample Git hooks were present locally and Git reported no custom hooks path at inspection time. Document the [hk installation and stash behavior](https://hk.jdx.dev/hooks) after disabling automatic Lintpile writes. A workspace-wide formatting fix can touch files beyond the staged list. Test a partially staged file before making that the default. Keep [downstream pre-commit integration](../.pre-commit-hooks.yaml) independent. Document that consumers supply the executable. For consumers on 4.4 or newer, [pre-commit](https://pre-commit.com/#unsupported) renamed the system language to `unsupported`. Retain the alias only while supporting older clients.
- Use the pinned environment for authoritative checks. Align Git checkout behavior with [EditorConfig](../.editorconfig) through [Git attributes](https://git-scm.com/docs/gitattributes) for LF text, with explicit exceptions for binary and byte-sensitive fixtures.
- The installed mutation CLI rejected `--in-place=false`. Remove that argument from the task, provision cargo-mutants explicitly and smoke-test the task with a small filtered run. Keep expensive mutation and corpus jobs scheduled.

### Align CI with release claims

The [workflow](../.github/workflows/ci.yml) already exercises two operating systems, uncached self-checks and a separate Kani job. Add locked Cargo invocations, dependency policy checks from [deny configuration](../deny.toml), schema drift detection and a reduced-feature build. Keep doc tests if switching CI to nextest. Use read-only contents permissions by default, pin external actions to reviewed full commit SHAs, set job timeouts and cancel superseded PR runs. [GitHub's workflow guidance](https://docs.github.com/en/actions/reference/security/secure-use) covers action pinning and token permissions.

**Separate binary delivery from registry publication.** Building in the monorepo works. An offline `cargo package --allow-dirty -p lintpile-files` inspection failed because the internal app dependency lacks a version. The YAML package file list omitted all eight embedded rule sources, which then lived above the crate directory. The sources have since [moved into the crate](../crates/lintpile-smells/src/patterns).

1. For the shortest path to binary distribution, build locked releases, record checksums and license notices, then exercise rules, check and dry-run in an empty directory with no companion rules. Verify the Windows runtime requirements on a clean machine.
2. For registry distribution, give internal [path dependencies compatible versions](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html#multiple-locations), package rule sources inside a crate, and verify extracted archives in dependency order. Include the declared license texts. CI should test each published artifact outside the workspace.
3. For offline source builds, merge the source replacement configuration printed by [cargo vendor](https://doc.rust-lang.org/cargo/commands/cargo-vendor.html) into project Cargo configuration. Run a frozen build with a clean Cargo home and a provisioned compiler. A populated developer cache can hide missing vendor configuration.

### Simplify dependencies selectively

The locked graph contains deprecated [serde_yaml](https://docs.rs/serde_yaml/latest/serde_yaml/) 0.9.34 directly and [serde-saphyr](https://docs.rs/serde-saphyr/latest/serde_saphyr/) 3.1.0 through ast-grep-config. Trial the latter behind a small parsing adapter for both rule metadata and configuration complexity. Compare multi-document input, scalar coercion, tags, aliases, duplicate keys, locations and all fixture outputs before switching. The two schemars generations, 0.8 and 1.2, are lower priority. Review a schema diff and editor compatibility before consolidating. The audit found no reason to replace the Rust engine, Rayon, petgraph or the YAML/native split.

## Architecture, Unreal and scale

**Architecture enforcement.** The [manifest reader](../crates/lintpile-arch/src/lib.rs) drops optional dependencies, misses target-specific tables and uses dependency keys even for renamed packages. The current boundary lists also omit some framework crates. Model declared edges separately from active edges. Allow the standalone app exception explicitly. Compare repo fixtures to [Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) for default, reduced and standalone builds. Keep Cargo optional for vendored clients and pass normalized facts through the engine to preserve rule purity.

**Unreal activation.** The native pack is enabled by default. An unrelated INI file under a config directory containing a single top-level assignment triggered a blocking Unreal syntax error without a configured engine target. Require explicit opt-in or strong project evidence for ambiguous formats. Treat heuristic C++ member checks as advisory until tested against macro aliases, comments, local variables and real reflected types.

**Unreal reference accuracy.** The [package reader](../crates/lintpile-unreal/src/uasset.rs) adds package-looking name-table strings to imports and infers redirectors from a name alone. Truncated tables can yield partial data. A name by itself cannot establish a hard edge or the class of an export. Keep candidates separate from confirmed imports, distinguish insufficient prefix from corruption, and attach a completeness flag. Compare a versioned fixture set with [Epic's dependency properties](https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/CoreUObject/UE__AssetRegistry__EDependencyPr-) before enforcing cycle or editor-reference errors. Include soft-only references, plugin mounts, redirects, ordinary names and headers larger than the prefix limit.

**BuildGraph.** [Local XML validation](../crates/lintpile-unreal/src/buildgraph.rs) is useful for syntax and literal dependencies. Includes, expansion and conditions change which nodes exist. Use [AutomationTool's preprocessing output](https://dev.epicgames.com/documentation/en-us/unreal-engine/how-to-use-buildgraph-for-unreal-engine) as a fixture oracle for selected configurations. Mark unresolved raw-script references provisional.

**Measure before adding a database or daemon.** The [engine](../crates/lintpile-engine/src/lib.rs) reads and hashes bytes before cache lookup. [File contexts](../crates/lintpile-core/src/rule.rs) copy text buffers, the [clone detector](../crates/lintpile-smells/src/clones.rs) rereads candidates and small assets can be read once in full and again by prefix. Benchmark a release binary on the same pinned corpus for cold, warm and one-file-change runs. Record median and p95 wall time, peak memory, actual filesystem bytes and diagnostic equality. First try reusing normalized token summaries, compiling architecture globs once and routing assets directly to bounded reads.

The default trace contained 847 events, 38 AST parses and no individual YAML rule timing. [Trace initialization](../crates/lintpile-telemetry/src/lib.rs) selects info while rule spans use debug. [Trace summaries](../crates/lintpile-app/src/trace_summary.rs) group by event name and discard rule arguments. Add opt-in rule-ID aggregation and reconcile summed worker time with wall time. For example, 830 ms of accumulated YAML work was recorded during a 147 ms parallel scan.

## Roadmap and evidence

The blueprint still lists several implemented capabilities as future work, including policy, caching, clone detection and architecture metrics. The distribution guide omits Unreal from default features. The prior-art document describes corpus fingerprint comparisons and syntax checks that the [current runner](../crates/lintpile-app/src/corpus.rs) does not perform. It records aggregate counts, reports total deltas and returns success even when convergence is false. A zero delta can conceal one new and one resolved finding.

Treat claims about AI authorship cautiously. [GitClear's observational analysis](https://www.gitclear.com/ai_assistant_code_quality_2025_research) reports changes in code movement and duplication across its dataset. [A controlled study of downstream maintenance](https://arxiv.org/abs/2507.00788) found no systematic advantage or disadvantage in its tasks. These studies measure different outcomes. Qualify the roadmap's numerical claims with the period, population and metric. Describe each smell by observable behavior and review false positives per language before changing severity.

### Recommended implementation order

1. **Protect user files.** Quarantine problematic fixes, make nonconvergence a failed no-write result and cover every fix with positive, negative, [golden output](https://semgrep.dev/blog/2022/testing-autofix-behavior-of-sast-rules/) and second-pass cases. Add CLI tests that verify bytes and exit codes together.
2. **Make checks trustworthy.** Fix snapshot selection, cache identity, occurrence-aware baselines and metadata validation. Compare full, scoped, cached and uncached reports against expected findings. Add agent-output and SARIF integration fixtures.
3. **Prove distribution.** Test an extracted binary and a clean offline source build. Gate registry publication separately. Publish a capability matrix identifying implemented features, experimental checks and validated environments.
4. **Calibrate before expanding.** Store per-finding corpus differences, fail on syntax regressions or nonconvergence, and record the effective configuration and revision. Validate Unreal against real projects before promoting heuristics or adding Unity, Godot, SCIP or a persistent service.
