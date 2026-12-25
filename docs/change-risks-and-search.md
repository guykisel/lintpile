# What will the next edit miss?

Prefer diagnostics that can name a specific second edit or demonstrate a broken assumption. A study of [inconsistent changes to clones](https://portal.fis.tum.de/en/publications/do-code-clones-matter/) found actual defects in the systems studied. In a separate [maintenance experiment](https://ieeexplore.ieee.org/document/6392174/), adjusting for size and change count removed the apparent increase in effort associated with the smells studied. Neither establishes a bug probability for a studio's code. Measure on historical changes with known outcomes before assigning confidence.

## Candidates for game projects

| Edit | What to show a reviewer | Correct lookalike or required evidence |
|---|---|---|
| Add an item rarity | The closed enum gained Mythic. The loot table handles it, the save codec still maps it to Common | An open registry may deliberately preserve a fallback. Require a declared exhaustive contract or compiler evidence |
| Extend a save record | Writer now emits a field between two existing fields. Reader still consumes the old sequence | Respect version branches, tagged fields, migrations and old fixture tests. Compare ordered operations for a known codec |
| Fix a boundary condition in one copy | Client clamps at the new limit while server prediction retains the previous condition | Show base and proposed snippets in review only where safe. An independent test oracle or intentionally divergent platform implementation should stay separate |
| Append a texture to one of two parallel lists | A paired iteration silently drops the last entry, or a sort permutes only one list | Prefer a collection of records if elements share a lifetime. Equal-length numeric buffers can be deliberate for SIMD or engine APIs |
| Add another argument of the same type | An insertion changes positional binding of width and height, or source and destination | Compare resolved signatures and callers. Consider named arguments or distinct unit types. See [clang-tidy](https://clang.llvm.org/extra/clang-tidy/checks/bugprone/easily-swappable-parameters.html) |
| Rename a field in some dictionary producers | A consumer still reads the old key on a reachable path | Trace values between specific producers and consumers. Optional and versioned fields need separate handling |

Prioritize closed contracts and dropped data. Mistakes in save formats can persist across releases. Frequency is unknown. Repeated parameter groups and broad collections probably generate more candidates, with lower confidence in a useful change. Replay real bug-fix histories alongside intentionally unchanged lookalikes. Count erroneous alerts and missed known defects separately.

The [current structural rule](../crates/lintpile-smells/src/structural.rs) counts distinct string comparisons. Its [test](../crates/lintpile-smells/src/lib.rs) uses four states. Counting states cannot prove one is absent. Use separate facts for declarations, consumers and target versions. A local tool can check a known pair without indexing every substring in the repo.

### When a dictionary is acting as a record

Look for several stable keys created together in multiple places and read together downstream. Promote a suggestion when constructors disagree about required fields, positions are hard to distinguish, or several sites repeat the same validation. A list of dictionaries is weak evidence in isolation.

- **Keep a mapping** for dynamic localization keys, caches and data keyed by arbitrary asset IDs. Keep lists for homogeneous sequences.
- **Describe the existing shape** with [TypedDict](https://docs.python.org/3.12/library/typing.html#typing.TypedDict) for Python JSON-shaped values. A type checker can catch unknown keys. External input still needs runtime validation.
- **Consider a [dataclass](https://docs.python.org/3.12/library/dataclasses.html)** when the application owns a stable record with defaults, behavior or invariants. Validate explicitly. Changing equality, mutation, field ordering or serialization can break clients. Avoid automatic conversion.

### Minimal local reproduction

On the dirty checkout at cd985d9, a temporary project with VCS disabled contained three Python functions returning `dict(zip(names, paths))`, with strict omitted, true and false respectively, plus a fourth file constructing a dictionary with path, width and height and a separate untyped function reading width and height with its last two letters transposed. Running `lintpile check --no-cache --format json` against the temporary configuration returned exit 0 and zero diagnostics. The functions alone establish no flow between the producer and consumer. This was a coverage probe, not a prevalence study.

With two names and one path, Python 3.12.9 retained only the first pair by default. Explicit strict mode raised ValueError. Check [Ruff B905](https://docs.astral.sh/ruff/rules/zip-without-explicit-strict/) first. Lintpile could add value by checking a studio contract requiring all asset IDs to receive a file, including when truncation was explicitly requested. Pairing with an infinite sequence is a valid counterexample. Duplicate keys can still lose data even with equal lengths.

## Does discovery need a persistent index?

**Recommendation.** Keep ordinary lint independent of a persistent text index. Search existing symbols, call sites and approved helpers first. Batch known literal queries during the existing file pass. For repeated interactive work, reuse the editor's project index where available or keep a compact symbol inventory in the session. Consider an optional persistent provider after measuring the actual cost of loading and refreshing large projects.

A trigram narrows literal candidates. It cannot by itself connect “find the asset sidecar” to a helper named meta_path, resolve visibility, or establish semantic equivalence. A [clone fingerprint](../crates/lintpile-smells/src/clones.rs) serves a separate purpose. The [engine](../crates/lintpile-engine/src/lib.rs) already reads bytes before cache lookup. Using [cached diagnostics](../crates/lintpile-engine/src/cache.rs) as an authoritative symbol inventory would miss relationships and stale edits.

### What belongs in Lintpile versus Zoekt?

See [large Perforce workspaces](large-workspaces.md) for alternatives, discovery costs and a reproduced input failure.

**Design recommendation, pending studio trials.** Start with local search and no required service. Let teams bring an existing code search backend. Defer building a general persistent text index. Keep the option to cache small, rule-specific facts when measurements justify it.

| Question | Best place to answer | Why |
|---|---|---|
| Where else do we stage a plugin DLL? | Existing search service or local text search | Interactive discovery can benefit from other repos and tolerate incomplete results when disclosed |
| Can this worker call that helper? | Lintpile with target, language and dependency information | A matching name may refer to an editor-only API, an inaccessible module or a tool absent from the worker |
| Does this pending submit break an unchanged consumer? | Lintpile using the exact proposed snapshot and relevant unchanged files | A shared index can predate the submit or describe another workspace |
| Which checks need to run again? | Lintpile's per-rule dependencies and validated summaries | Text search cannot establish that an include, macro expansion or target change left the analysis unchanged |

**What was verified.** The [Zoekt README](https://github.com/sourcegraph/zoekt/blob/main/README.md) documents local directory and Git indexing, symbol-aware ranking and an optional JSON search endpoint. At revision 273b279f1963 the [directory indexer](https://github.com/sourcegraph/zoekt/blob/273b279f1963/cmd/zoekt-index/main.go#L176-L226) walks files and can skip oversized contents. This makes a materialized Perforce workspace a possible input. Changelist selection and mapping depot paths to workspace paths would still need an owner. [Match versions](https://github.com/sourcegraph/zoekt/blob/273b279f1963/api.go#L45-L54) describe a commit when available. [Skipped-file statistics](https://github.com/sourcegraph/zoekt/blob/273b279f1963/api.go#L373-L390) can expose partial work. Neither confirms coverage of an arbitrary pending change. This was a source review. The SQLite experiment below did not measure Zoekt.

**Smallest integration worth trying.** First test whether the team or its coding agents already get good candidates directly from their search tools. If so, let Lintpile assess a supplied candidate path and symbol. Add an optional provider only if it improves that workflow. Accept repository, revision when known, path, range, symbol and completeness information. A studio adapter can translate its service's results without adding a service dependency to every binary. Keep external queries opt-in, scoped to the caller's permissions, and avoid persisting private source excerpts.

**Failure test.** Start with a helper in the indexed revision. Rename it locally, delete a second helper and add an unsubmitted replacement. Verify positive hits against the selected bytes, discard deletions and search the local changes too. Repeat with different staged and working contents. If the indexed base is unknown, the delta is incomplete or the service is unavailable, fall back to the required local scope for enforcement. A positive match can be verified cheaply. A negative search result alone cannot clear a blocking check.

**When to revisit.** Measure the extra *usable* helper hits beyond the team's existing search workflow and time to first usable result. For blocking checks measure end-to-end CI time with correct diagnostics. If repeated local analysis dominates, first persist the smallest reusable facts, such as resolved task declarations and reverse dependencies. Include extractor version, input content and all relevant target, configuration and dependency inputs in invalidation. A general local text index is worth another look if large offline studios have sustained interactive demand and simpler alternatives miss their latency targets.

### Local experiment

Prediction beforehand: repeated selective queries should benefit more than one-shot invocations. The [experiment script](../experiments/search_cost.py) reads committed Rust files from commit `cd985d91921f` via git archive. Run from the workspace root with Python supporting FTS5.

```sh
mise exec -- python experiments/search_cost.py
mise exec -- python experiments/search_cost.py --expanded
```

The expanded dataset repeats the 34 source files 32 times, changing one identifier in the additional copies. This creates one rare hit and many repeated symbols. Windows 11 build 22631, AMD64 family 25 model 116, Python 3.12.9, SQLite 3.45.3, single querying thread. Three warmups then 20 timed runs per operation. Cells are median / nearest-rank p95 milliseconds. Both processes exited 0. The four supported literal queries returned identical file IDs on every timed iteration.

| Dataset | Source bytes | DB bytes including text | Create and commit | Same-length edit and restore, two commits | Sampled process peak bytes |
|---|---:|---:|---:|---:|---:|
| 34 files | 408,057 | 1,388,544 | 38.170 / 42.334 | 9.132 / 12.494 | 27,279,360 |
| 1,088 synthetic files | 13,057,824 | 41,054,208 | 1,774.697 / 2,686.653 | 12.950 / 30.577 | 30,695,424 |

| Literal and synthetic hit count | Resident Python scan | Open trigram DB | Reopen DB per query |
|---|---:|---:|---:|
| compute_fingerprint (1) | 1.341 / 1.381 | 0.365 / 0.381 | 1.732 / 2.264 |
| WorkspaceContext (288) | 0.791 / 0.809 | 0.806 / 0.869 | 2.216 / 2.712 |
| zz_missing_symbol (0) | 1.190 / 1.496 | 0.037 / 0.041 | 0.416 / 0.454 |
| let (960) | 0.533 / 0.618 | 0.324 / 0.329 | 0.847 / 0.924 |

On the original 34 files the rare query took 0.040 / 0.045 ms scanning, 0.064 / 0.067 ms open and 0.427 / 0.564 ms reopened. On the expanded input that rare query would need roughly 1,820 repeats to repay initial construction at the measured median saving, even before updates. This estimate assumes resident source is already available. No direct conclusion about cold disk search or a production Rust CLI follows.

**Counterexample.** A two-character query for id matched 25 original and 800 expanded files linearly, versus zero with MATCH. The [SQLite 3.45.3 tokenizer](https://github.com/sqlite/sqlite/blob/version-3.45.3/ext/fts5/fts5_tokenize.c#L1283-L1292) returns before emitting a token when it cannot fill three characters. The [FTS5 manual](https://sqlite.org/fts5.html#the_trigram_tokenizer) documents this limit. Fall back to direct search for short terms. SQLite is [public domain](https://www.sqlite.org/copyright.html). This experiment uses Python's existing SQLite support. Shipping it in Lintpile would add binding, feature, storage, private source retention and invalidation costs.

**Limits and decision test.** Warm OS caches, separate timing blocks, synthetic repetition and Python overhead all matter. Sampled peak working set covers the whole process. Reopening a connection excludes process startup. The experiment explicitly updates a known row and checks changed and restored results. It does not test discovering changes. Before adopting persistence, replay real studio tasks against cold and warm ripgrep, symbol lookup and indexed lookup including startup, indexing, edits and cleanup. Check an edit with restored timestamp, renames, ignored paths, deleted symbols and staged versus working copies. Require matching results or explicit fallback. Reconsider when cumulative latency saved over real sessions exceeds build and refresh cost and the provider fits the team's disk and privacy budget.
