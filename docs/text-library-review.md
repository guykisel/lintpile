# Text and search libraries for Lintpile

Reviewed 2026-12-23 against the workspace at `cd985d9`. This is a selection review, with no new dependencies or comparative speed measurements. Recheck the exact selected release, features, license metadata, supported targets and dependency tree before adoption.

## Recommendation

Start with the failure mode, the transferable idea, its limitations and a test that could disprove the proposed benefit. Evaluate a dependency only after identifying a gap in the current implementation. See [player-facing text review](player-text-review.md) for an application of this approach to BadWords and Matcher.

Keep the current matcher. Test how Lintpile uses it before evaluating replacements. Prioritize correctness of trigger filtering and bounded text handling over raw substring throughput. Optional report processing and document extraction can evolve independently of the shipped linter.

The [workspace](../Cargo.toml) already depends on [aho-corasick](https://github.com/BurntSushi/aho-corasick) 1.1.5 through [lintpile-smells](../crates/lintpile-smells/src/lib.rs). The loader builds one matcher per rule with triggers. The file check filters by language, severity, targets and path, then queries each eligible matcher. Rules without triggers always pass the literal filter. Shared structural checks may still require an AST. Of 26 rule IDs in the eight YAML files under rules at review time, 13 declare triggers. At that scale there may be little benefit from changing the matcher.

| Project | Fit | Decision |
|---|---|---|
| [aho-corasick](https://github.com/BurntSushi/aho-corasick) | Multi-pattern matching across one file | Baseline. Prototype one trigger index per language if profiles justify it. |
| [daachorse](https://github.com/daac-tools/daachorse) | Compact double-array implementation with overlapping matches | Compare only for large studio dictionaries. Measure construction, memory and full checks including cold CLI starts. |
| [StringZilla](https://github.com/ashvardanian/StringZilla) | Accelerated byte search, sorting and edit distance, with [Rust bindings](https://github.com/ashvardanian/StringZilla/tree/main/rust) | Defer until a measured byte-processing bottleneck is isolated. Check native build, fallback and cross-compilation costs on each supported target. |
| [bytelines](https://github.com/whitfin/bytelines) | Streaming byte lines from large external manifests or logs | Trial for a streaming importer. FileContext already carries buffered bytes and source diagnostics need original offsets. Test limits on individual lines and CRLF. |
| [edit-distance](https://github.com/febeling/edit-distance) | Misspelled rule IDs, BuildGraph arguments and known tag suggestions | Start with a short same-namespace candidate list. Compare with [strsim](https://github.com/rapidfuzz/strsim-rs), already transitive through clap_builder. A direct use still needs an explicit dependency. Bound lengths and counts. Avoid automatic renames. |
| [nucleo](https://github.com/helix-editor/nucleo) | Interactive rule or asset picker | Consider for editor search. Ranked fuzzy results are unsuitable for deciding dependency identity. Review [matcher manifest](https://github.com/helix-editor/nucleo/blob/master/matcher/Cargo.toml) before packaging. |
| [qp-trie-rs](https://github.com/sdleffler/qp-trie-rs) | Prefix queries over mount points, paths and hierarchical tags | Compare against ordered maps and component-aware prefix tests first. Distinguish Game/Art from Game/Artist. |
| [rust-unic](https://github.com/open-i18n/rust-unic) | Unicode data and normalization | Check Unicode data version for the specific component. The README includes an old Unicode 10 example. Filesystem equivalence also depends on OS, volume and comparison mode. Verify against real filesystem fixtures. |
| [loki_text](https://github.com/roquess/loki_text) | General search, transformations and replacements | No identified gap. Preserve structural match locations and existing fix conflict and convergence handling. |
| [ripgrep-all](https://github.com/phiresky/ripgrep-all) | Adapter design for searching heterogeneous documents | Useful design reference for format discovery. Keep conversion optional and account for external tools. Extracted text needs source mapping before it can support precise diagnostics. |
| [anymd](https://github.com/SylphxAI/anymd) | Local extraction of studio style guides, spreadsheets and QA documents | Possible opt-in preparation step outside checks. Record input identity, extractor version and source locations. Avoid edits against transformed text. |
| [rlm-rs](https://github.com/zircote/rlm-rs) | Exploring very large reports using chunking, storage and model orchestration | Keep separate from deterministic checks. Evaluate retention and private data boundaries before analyzing studio logs. |
| [rake-rs](https://github.com/yaa110/rake-rs) | Multilingual keyword extraction | Potential aid to group historical failure descriptions. Compare against stable diagnostic IDs and normalized command failures first. Keywords cannot establish root cause. |
| [leakguard](https://github.com/ptukovar/leakguard) | Best-effort redaction of free-form output | Evaluate as an additional filter using synthetic examples only. Omit declared sensitive values before formatting. Test benign text, false positives, missing coverage and each renderer. Keep source spans tied to original bytes. See [safe logging](ci-toolchains.md#safe-logging-and-sensitive-inputs). |

## Experiment before changing the YAML matcher

1. Compare current per-rule matchers with a shared per-language literal-to-rule index. Keep rules without triggers eligible. Deduplicate literals while retaining all rule owners. Collect overlapping matches. For example, one occurrence of StaticLoadObject must also satisfy a rule triggered by LoadObject. Avoid changing ordering, gating or severity.
2. Use a reference scan with literal filtering disabled to catch invalid triggers. Compare exact findings and proposed fixes, including duplicates, shared prefixes, comments, Unicode, case differences and target exclusions. Test parser errors and the fallback when index construction fails.
3. Follow the [benchmark protocol](benchmarking.md) on current rules and larger synthetic packs. Separate no-hit, sparse-hit and dense-hit files. Include cold starts, uncached scans and cache hits. Measure matcher construction, prefilter time, retained memory, parse count and total latency. The existing YAML rule span starts after selection, so it cannot measure time saved in that filter.
4. Require repeatable end-to-end improvement and equivalent results before replacing or adding a matcher. Review build time, binary size and offline packaging.

## Dependency policy

The [workspace allowlist](../deny.toml) currently excludes MPL-2.0 and AGPL-3.0-or-later. The [nucleo matcher](https://github.com/helix-editor/nucleo/blob/master/matcher/Cargo.toml) and [qp-trie](https://github.com/sdleffler/qp-trie-rs/blob/master/Cargo.toml) manifests identify MPL-2.0. The [ripgrep-all manifest](https://github.com/phiresky/ripgrep-all/blob/master/Cargo.toml) identifies AGPL-3.0-or-later. Treat these as review items before adding them. No policy change is proposed. Check package manifests rather than repository badges alone. For example, [aho-corasick](https://github.com/BurntSushi/aho-corasick/blob/master/Cargo.toml) offers an MIT option.
