# Checks worth running on Lintpile

Treat a smell as a prompt to inspect observable behavior. Authorship is irrelevant. [Ghammam and Almukhtar's study of agent-authored build changes](https://arxiv.org/abs/2601.16839) found issues including missing error handling and hardcoded paths. It also found improvements. Those build-system results motivate tests of our workflows and setup scripts. They do not estimate defect rates in this Rust codebase.

## What to run

| Question | Current check | Counterexample to keep |
| --- | --- | --- |
| Can a crate hide a forbidden edge behind a Cargo alias? | Resolve the dependency table's `package` field for direct normal and build dependencies. Look up the actual module when reporting related locations. | A local alias with a different package name. |
| Are two declarations one typing mistake apart? | `smells/similar-function-names` compares siblings in one syntax tree. Return both locations as a low-confidence hint. | Separate types can use the same verbs. ripgrep's `test_glob` and `test_iglob` exercise distinct flags. |
| Did a loop recreate a library operation? | `smells/rust-manual-contains` matches an iterator equality search. `smells/python-identity-comprehension` matches copying a sequence without transformation. | An equality test with side effects or a shadowed Python builtin. Filtered and transformed comprehensions should stay quiet. |
| Can extensionless scripts escape language checks? | Try a recognized shebang for an extensionless file after ordinary language detection fails. Handle direct interpreters and `env -S`. | Text inside the script or an unrelated file extension must not change the grammar. |
| Did a partial conflict resolution leave a closing marker? | `files/no-merge-conflicts` covers opening markers and unmatched closers. A complete block produces one report. | An equals-sign underline is a common heading. |

### Architecture

[Cargo's dependency specification](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html#renaming-dependencies-in-cargotoml) distinguishes local names, packages and platform conditions. Maintain two graph questions. A declared dependency may violate layering even when disabled. A build cycle must exist in a compatible feature and platform selection. Taking the union of mutually exclusive target edges can invent cycles.

For the next experiment, compare the manifest graph to [Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) on this workspace. Capture default features, each standalone pack and the reduced CLI separately. Compare package IDs and dependency kinds, recording workspace aliases, optional dependencies and target conditions as separate omissions. Keep metadata collection an explicit validation task so checking a vendored tree stays offline.

### Identifier evidence

[typos](https://github.com/crate-ci/typos/blob/main/docs/design.md) supplies dictionary evidence. Our complementary check uses local declarations as its vocabulary. A tree parent bounds the comparison. Names contain 8 to 64 ASCII letters or underscores. Probe adjacent lowercase transpositions and a single extra lowercase letter within a word, without comparing every pair. Skip overloads with the same spelling, numbers, added prefixes and trailing plurals. Different lexical environments never share a bucket.

An initial scan of pinned ripgrep produced one hint for the two flag tests above. Excluding insertions at word boundaries removed that finding. The regression suite seeds both a transposition and a repeated letter. This demonstrates detection on controlled cases. It gives no real-world precision estimate. Before trying project-wide similarity, gather labeled pairs from actual fixes, group by module and symbol kind, and require evidence from references or unresolved calls. Never rename from spelling alone.

### Library idioms and file handling

[pyupgrade](https://github.com/asottile/pyupgrade) makes version selection part of modernization. [Ruff C416](https://docs.astral.sh/ruff/rules/unnecessary-comprehension/) and [clang-tidy's starts/ends check](https://clang.llvm.org/extra/clang-tidy/checks/modernize/use-starts-ends-with.html) provide narrow examples. Keep type-dependent suggestions advisory. Validate receiver methods, evaluation count, builtin shadowing and the minimum language version before offering a fix.

[identify](https://github.com/pre-commit/identify) combines filename, mode and content evidence. The next useful test corpus should contain extensionless scripts, ambiguous headers, BOMs before shebangs, mixed newlines, binary data with text extensions and executable files checked out on different hosts. Compare the stored blob to the working copy before attributing findings to upstream. For example, Catch2's 293 scanned files initially had LF in Git and CRLF on disk. The [source setup](../scripts/setup_corpus.py) now sets the checkout policy before materializing any files.

### File classification lessons from identify

At [the reviewed revision](https://github.com/pre-commit/identify/blob/94ca31695f122a5e07178be8e3d5f76adcf69782/identify/identify.py), `identify` keeps several tags per path. It handles special files first, checks known names and suffixes, then considers interpreter and encoding evidence when needed. Interpreter lookup strips trailing version components. Its fallback checks the first KiB for control bytes. An extension can suggest a file family while leaving the encoding open.

[Lintpile's path facts](../crates/lintpile-core/src/file_id.rs) use the exact name and extension tables of [prek-identify 0.6.2](https://github.com/j178/prek/blob/8b60ba11d50f6c73a33886d70a78876893a6b925/crates/prek-identify/src/tags.rs#L1125) (MIT), not its filesystem or interpreter APIs. Review the accepted names and aliases on updates. This costs a PHF macro and a transitive filesystem dependency including Tokio's `fs` feature, but avoids maintaining another catalog. The smaller [file-identify](https://github.com/grok-rs/file-identify#readme) is archived and its [successor](https://github.com/grok-rs/snp/blob/1e0e0eb2834cb957073e1fb3d4e95e9137095ce4/crates/snp-identify/Cargo.toml) is internal.

- File coverage uses case-sensitive text names, not merged tags from any dotted component. `Dockerfile.bin` need not be text. [Strict coverage tests](../crates/lintpile-cli/tests/regression/source_coverage.rs) distinguish skipped binary inputs from clean text.
- File hygiene, Unreal and clones share C++ candidates, including `.hh` and `.hxx`. The broader `c++` tag includes `.mm` and `.inl`, outside that contract. [Clone tests](../crates/lintpile-cli/tests/regression/cache_parity.rs) check both reported paths and shortened controls. Parser eligibility remains separate.
- Use plain JSON, TOML and YAML suffixes for structural metrics and the YAML subset for rule discovery. A notebook can carry the `json` tag without being a config. PowerShell comments include modules and data files; clone selection recognizes only `.ps1` of that family.

Two cases now have regression tests in [Lintpile's parser selection](../crates/lintpile-smells/src/lib.rs). Extensionless scripts accept numeric Python 3 versions, including through `env -S`. Lintpile keeps checking script contents without requiring the host executable bit, which varies across checkouts. The [Tiled sample](benchmarking.md#games-and-content-libraries) also demonstrates why filename evidence alone is insufficient. A leading XML declaration excludes a `.tsx` tileset from JSX parsing and source clone checks. Bare JSX elements remain eligible.

Keep [content inspection](../crates/lintpile-core/src/rule.rs) independent from language selection. Lintpile already has the bytes and needs actual UTF-8 validity for spans and edits. Before widening a shared predicate, measure disagreement between parser, clone and file checks on known filenames, extensionless scripts, XML tilesets and binary assets. Preserve the evidence behind each decision so a skipped file can be explained.

[Format identification](../crates/lintpile-formats/src/identify.rs) preserves the local probe's extent and partial signatures. [infer 0.22.0](https://github.com/bojand/infer/blob/cb05400c5f43e07200fbc1c5753e15946e9b1de8/src/lib.rs#L237-L239) (MIT, no default features or transitive dependencies) supplies generic matches like FLAC and WebAssembly. Even ordinary text can start with `fLaC`. A match can change encoding advice, not suppress a finding. Its [PNG detector](https://github.com/bojand/infer/blob/cb05400c5f43e07200fbc1c5753e15946e9b1de8/src/matchers/image.rs#L30-L32) accepts four bytes; keep that sample insufficient. [file-format](https://github.com/mmalecot/file-format/blob/f5de0866f26ea2a49c2488e48aab08fe04110cb0/src/formats.rs#L4945-L4950) includes key header literals in its compiled table that triggered secret scanning of build artifacts. Consider [wiza's underlying slice matcher](https://github.com/qjerome/magic-rs/blob/faf2a5ed2f36a3a4da06a0536333451ee3f73561/pure-magic/src/lib.rs#L4243) if a consumer needs multiple matches and can justify a compiled magic database. [Python puremagic](https://github.com/cdgriffith/puremagic/blob/0caa0c687ea52ab069ad888259f52e441b2849da/puremagic/main.py#L159-L213) also uses footer evidence: a prefix end must never stand in for EOF.

### What other detectors contribute

| Approach | Useful technique for Lintpile |
| --- | --- |
| [GitHub Linguist](https://github.com/github-linguist/linguist/blob/main/docs/how-linguist-works.md) and [go-enry](https://github.com/go-enry/go-enry/blob/master/common.go) | Narrow candidate languages in stages. Explicit overrides, names, shebangs, XML declarations and language heuristics can settle a decision before statistical classification. Keep generated and vendored status separate from language. |
| [Hyperpolyglot](https://github.com/monkslc/hyperpolyglot) | This Rust implementation reports the strategy that made the decision and adds a heuristic for ambiguous C-family headers. Keep it as a comparison: [the published detector](https://github.com/monkslc/hyperpolyglot/blob/59bb6a4d7383203c057ea78ee99a09078b7c6a2b/src/lib.rs#L136-L170) opens its own path. Lintpile needs the selected snapshot and target-aware header evidence. |
| [Shared MIME-info](https://specifications.freedesktop.org/shared-mime-info-spec/latest/ar01s02.html) | Combine weighted path patterns, byte signatures and XML root information. Try a project-specific path mapping before a generic suffix. |
| [file and libmagic](https://man7.org/linux/man-pages/man1/file.1.html) and [infer](https://github.com/bojand/infer) | Look for recognizable headers in the bytes Lintpile already reads. A signature match is evidence about a format and can conflict with the role a file plays in a project. |
| [Magika](https://github.com/google/magika) | Use a learned content classifier as an optional comparison on ambiguous inputs. Measure errors, startup time and package size before considering a runtime dependency. |

#### Spot check on pinned game samples

On Windows, Git's bundled `file` 5.48 in brief mode produced the following results for 153 files from the [game](benchmarking.md#games-and-content-libraries) and [source](benchmarking.md#source-samples) selections. To repeat, run `file -b` on each selected file with the same magic database. This is a comparison of evidence on selected formats. Only `file` was run across this set.

| Inputs | Observed result | Additional evidence Lintpile can use |
| --- | --- | --- |
| 5 Tiled TSX files and 1 Khronos GLB | All five XML documents and the glTF 2 binary were recognized | An XML declaration resolves a misleading source extension. A GLB header identifies the container. |
| 38 glTF documents, 15 Unity assembly definitions, 21 Unreal plugin descriptors and 1 Unreal project | All 75 were JSON | Suffix, project root and expected fields determine which schema and reference checks apply. |
| 10 Godot scripts, 14 Godot scenes and 10 Defold scripts | All 34 were ASCII text | Check the [Godot scene descriptor](https://docs.godotengine.org/en/stable/engine_details/file_formats/tscn.html) and scope [Defold script](https://defold.com/manuals/script/) handling to Defold projects. |
| 38 Khronos binary buffers | 36 generic data results and two Photoshop color swatch matches | Check the referring glTF document before assigning a role to a raw buffer. |

The two unexpected matches were [primitive mode 00](https://github.com/KhronosGroup/glTF-Asset-Generator/blob/3d99767e9a67fbfe109f0d298c1e8d909bcac9db/Output/Positive/Mesh_PrimitiveMode/Mesh_PrimitiveMode_00.gltf) and [07](https://github.com/KhronosGroup/glTF-Asset-Generator/blob/3d99767e9a67fbfe109f0d298c1e8d909bcac9db/Output/Positive/Mesh_PrimitiveMode/Mesh_PrimitiveMode_07.gltf). Both buffer URIs named the corresponding local file and both declared lengths matched disk (12,288 and 16,384 bytes respectively).

For the next experiment, record the byte format, parser candidates and project role separately. Keep local signature checks in the file pass. Resolve references in the workspace pass using the existing read-only filesystem. Preserve conflicting evidence for diagnostics and leave uncertain inputs out of automatic edits. Include [Git LFS pointers](https://github.com/git-lfs/git-lfs/blob/main/docs/spec.md) as a control because sample setup skips LFS downloads.

### What hook runners can teach Lintpile

The most useful pattern is to ask which facts a rule needs before doing extra work. The three implementations make different choices about when to compute and share them.

| Source reviewed | Implementation detail | Application to Lintpile |
| --- | --- | --- |
| [pre-commit classifier](https://github.com/pre-commit/pre-commit/blob/e2d26b6868e6eeb7cced42d72e49efb5530876d4/pre_commit/commands/run.py#L73-L110) | Caches the tags for each filename on the classifier. Filters combine required tags, alternatives and exclusions. | Start with one result per input in a scan. A path alone cannot identify the contents across staged, working tree and post-fix views. |
| [snp classifier](https://github.com/grok-rs/snp/blob/1e0e0eb2834cb957073e1fb3d4e95e9137095ce4/crates/snp-identify/src/classify.rs#L143-L171) and [filter](https://github.com/grok-rs/snp/blob/1e0e0eb2834cb957073e1fb3d4e95e9137095ce4/crates/snp-files/src/filter.rs#L38-L76) | A pure function returns a final result or a request for bytes. The filter computes its needs from positive **and excluded** tags. | A rule excluding binary files needs encoding evidence even when its positive filter only names an extension. Preserve an unknown state if the bytes were unavailable. |
| [snp file table](https://github.com/grok-rs/snp/blob/1e0e0eb2834cb957073e1fb3d4e95e9137095ce4/crates/snp-files/src/table.rs#L1-L31) | Allocates columns for requested facts on demand. It can reuse trusted Git modes for file kind while still checking executable status separately. | Preserve the origin of metadata. A staged blob, its temporary copy and a working tree file can have different modes. Keep the current cross-platform shebang behavior. |
| [prek query planner](https://github.com/j178/prek/blob/72097f991fdabc9ccd1443749e2ea14393708d90/crates/prek/src/cli/run/filter.rs#L395-L463) and [tag cache](https://github.com/j178/prek/blob/72097f991fdabc9ccd1443749e2ea14393708d90/crates/prek/src/cli/run/filter.rs#L167-L187) | Combines requirements across selected hooks and owning projects, then computes results in parallel by file index. Deleted paths use their recorded mode. | Combine requests from enabled packs after path filtering. Include unchanged graph inputs when required. A file shared by projects must satisfy both sets of requirements. |
| [prek table generator](https://github.com/j178/prek/blob/72097f991fdabc9ccd1443749e2ea14393708d90/crates/prek-identify/gen.py#L10-L58) | Imports upstream identification tables and isolates deliberate overrides and exact filename aliases. | Keep engine-specific exceptions small, documented and tested. If importing a catalog, pin the source, review its license and generate offline Rust data during maintenance. |

#### First experiment

1. Establish a reference test before changing the engine. [snp's oracle tests](https://github.com/grok-rs/snp/blob/1e0e0eb2834cb957073e1fb3d4e95e9137095ce4/crates/snp-files/tests/identify_oracle.rs#L1-L8) use a generated fixture tree and [compare partial decisions with complete tags](https://github.com/grok-rs/snp/blob/1e0e0eb2834cb957073e1fb3d4e95e9137095ce4/crates/snp-files/tests/identify_oracle.rs#L239-L294). Use Lintpile's existing behavior as the reference for intentional differences such as extensionless Python on Windows. Compare eligibility, diagnostic fingerprints and failure behavior. Exercise exclusions alone and ask for additional evidence after a partial result.
2. Trace the [file pass](../crates/lintpile-engine/src/lib.rs) and [clone pass](../crates/lintpile-smells/src/clones.rs). The engine already reads eligible bytes to fingerprint them before cache lookup. A separate header read would add work on this path. Clone detection reopens eligible source files and excludes XML tilesets after reading them. Try carrying the XML decision in the [workspace summary](../crates/lintpile-core/src/rule.rs) and [cache entry](../crates/lintpile-engine/src/cache.rs) so those files can be excluded earlier. A cache schema change must invalidate old entries. Keep the full read for actual source tokenization.
3. Test a Tiled tileset and genuine JSX with identical suffixes, including a staged XML version with unstaged JSX at the same path. Check the file-level decision against the staged blob. Compare cold and warm workspace clone results separately. Include a C++ header under different targets and an oversized text file. The engine sets the binary flag for skipped large files, so preserve the reason for skipping before inferring format.
4. Count opens, bytes read and parser calls alongside [timing and peak memory](benchmarking.md). [snp measures filtering time](https://github.com/grok-rs/snp/blob/1e0e0eb2834cb957073e1fb3d4e95e9137095ce4/crates/snp-files/tests/perf.rs#L1-L6) and [name-only memory use](https://github.com/grok-rs/snp/blob/1e0e0eb2834cb957073e1fb3d4e95e9137095ce4/crates/snp-files/tests/memory.rs#L1-L8) separately. Set budgets from Lintpile workloads. Adopt a more complex storage layout only if profiling shows it helps.

This is a source review and proposed experiment. No performance comparison between the runners was made.

## Validation

Use [the corpus guide](benchmarking.md) for pins and scope. Run `mise run verify` for fixtures and self-analysis, then `mise run corpus-samples`. Review new and resolved locations before changing severity. Keep the fully packaged Lyra project separate from the source checkout. Repeated INI keys require review against Unreal's actual array handling before they can justify a blocking policy.
