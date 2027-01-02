# Writing and testing rules

Before choosing an implementation, [compare coverage](principles.md#prioritize-gaps-in-coverage) in the intended project context. For a port, identify the original check and the gap in the destination stack.

Prefer YAML for rule policy when a selector, [shared matcher](architecture.md#capability-inventory) or [binding guard](#filter-python-calls-by-declaration) can express it clearly. Keep parsing, name resolution and graph traversal in Rust. Choose a stable, namespaced rule ID. Describe the observable problem, confidence and a specific remediation.

Run `mise run lint-rules` or `lintpile lint-rules tests --format json` for a private project whose fixtures live under tests. Review the [rule audit examples](rule-audit.md) before trusting a passing fixture. Test a positive case without its annotation and isolate it from unrelated triggers.

Keep each pack and its adjacent `tests/` fixtures with its owner. The [cross-language smells](../crates/lintpile-smells/src/patterns) ship with the standalone smells linter. The [Unreal patterns](../crates/lintpile-unreal/src/cpp/patterns) live beside the native Unreal analyzer in a dependency-free data crate so YAML-only builds still embed them. The workspace loads [repository policy](../crates/lintpile-cli/rules/project) from disk. Consumer projects still default to `rules/`.

Both `test-rules` and `lint-rules` accept multiple fixture directories. Each root preserves its own relative paths for rule filters. Give fixtures unique pack-relative paths so the audit can distinguish them. Run the mise tasks to test all packs together and compute coverage once.

`test-rules` checks that primary and related byte ranges in the fixture file fall on UTF-8 boundaries and within the file. It numbers related locations from 1 in diagnostic order. A valid range can still point to the wrong text. Test the intended target separately, especially for references to other files.

For YAML source examples, put annotated `.yaml` or `.yml` files in a fixture directory **outside** configured rule directories. Pass it to both commands. Rule loading treats every YAML file under a rule directory as policy. During fixture discovery the YAML pack skips files that decode as rule definitions, including multi-document packs with assertion-like comments or patterns. Ordinary scans are unchanged.

To test what a rule proposes, pass the diagnostics from `check_file` to [`assert_proposals`](../crates/lintpile-test-support/src/proposals.rs) in a Rust test. For one path and rule, list each expected diagnostic byte span with `Proposal::Absent` (hit without a fix), `Kind` (safety only) or `Exact` (safety and ordered edits). Repeat entries for duplicate matches. An empty list means no hit. See [same-line YAML matches](../crates/lintpile-smells/src/proposal_tests.rs) and the [native grouped edit](../crates/lintpile-files/src/lib.rs). An unchanged file alone cannot distinguish a missing proposal from one skipped by policy. Keep final-byte and convergence checks separate.

Run `mise run test-rules` for fixture changes. It compares YAML diagnostics with literal triggers enabled and bypassed on a second copy with directive text masked. A rule name in a comment can otherwise make a broken trigger pass. Keep each tricky positive in its own file when another example could supply the trigger. The comparison works at file scope and both modes can still agree on an incorrect answer.

Run `mise run test-rule-quality` for the [seeded mutations and comparison probes](rule-testing-strategy.md#challenge-a-new-rule). Use the [rule review checklist](rule-audit.md#review-a-proposed-rule) when choosing between YAML, native Rust and an existing analyzer.

Before moving a rule to Rust, ask whether two different policies could use the same evidence. Compare a local matcher and a shared utility first. If neither handles the counterexamples clearly, expose the smallest read-only fact both policies need. Keep a native check when the decision itself needs control flow. Follow the [declarative rule contract](decisions.md#2026-12-30--declarative-rule-contract): describe the match, not an execution sequence.

## Rule maturity

For each new first-party rule, declare how far you have validated its documented claim. Link the scope and limitations using the YAML top-level `url` or native `docs_url`. See [the Rust macro check](../crates/lintpile-smells/src/patterns/rust-smells.yaml) (`lintpile.maturity: preview`) and [the native Python check](../crates/lintpile-smells/src/python_debugger.rs) (`maturity: lintpile_core::RuleMaturity::Preview`).

- **experimental**: testing a hypothesis. Keep adoption advisory. Even an exact high-confidence match may be of uncertain value.
- **preview**: positive and quiet controls plus representative examples support trying the rule, with gaps still under review.
- **stable**: reviewed for routine use within the stated scope. This can include a medium-confidence heuristic with understood exceptions.
- **unassessed**: no assessment supplied. Never infer stability from age, pack or severity.

The Rust check recognizes a bare `dbg!` macro invocation by spelling, not its definition. A local macro can shadow it and qualified invocations are outside the check. [Replay](upstream-replay.md) supports preview, not a claim about usefulness across projects. The [Python replay](linter-corpus.md#2-compare-an-annotated-behavior) likewise has known misses. Neither decision changes policy.

Before changing maturity, [review unique value and overlap](rule-portfolio.md#review-a-deployed-rule) ([#175](https://github.com/guykisel/lintpile/issues/175)). Compare labeled catches and misses with enabled alternatives. Have two reviewers independently judge correctness and usefulness, record disagreements and limits ([#78](https://github.com/guykisel/lintpile/issues/78)) and retain the evidence in the review, not a catalog score. Revisit the decision when scope or evidence changes.

`rules` and `explain` show the winning declaration, including in JSON. Maturity never selects rules, gates findings or certifies edits. Existing YAML, older serialized metadata and `RuleMetadata::new` default to `unassessed`. Use exact lowercase spellings; null and unknown values fail. Older YAML loaders reject the new key. Rust struct literals for `RuleMetadata` and `LintpileRuleExt` need `maturity: lintpile_core::RuleMaturity::Unassessed` for legacy entries. Strict JSON consumers must allow the new field. Catalog changes can change baseline provenance without changing finding fingerprints.

## Filter Python calls by declaration

A build script may import `sleep` but also accept a callback named `sleep`. To review only calls to an imported name, put a positive guard under `lintpile`, outside the structural selector:

```yaml
id: studio/imported-sleep
language: Python
severity: warning
message: Review a possible blocking wait
rule: {pattern: 'sleep($DELAY)'}
lintpile: {python_callee_binding: import}
```

In `[sleep(1) for sleep in (sleep(2),)]` after `from time import sleep`, only `sleep(2)` qualifies. The first iterable sees the outer import. The element calls the loop variable. Use `parameter` instead of `import` to select calls through parameters, for example to review [callbacks inside a render function](../crates/lintpile-smells/src/utility_tests.rs).

For `time.sleep(2)`, check the declaration of `time` instead:

```yaml
id: studio/imported-wait
language: Python
message: Review a possible blocking wait
rule: {pattern: 'time.sleep($DELAY)'}
lintpile: {python_receiver_binding: import}
```

This matches after `import time` but not in `def render(time): time.sleep(2)`. To review injected audio calls instead, pair `audio.play($CLIP)` with `python_receiver_binding: parameter`. The receiver must be a single unparenthesized identifier. Factories, subscripts and chains such as `game.audio.play(clip)` do not qualify.

Choose at most one binding guard. Both require a Python `call` selector without a fix. Neither proves the module of origin, runtime type or behavior. Missing or conflicting declarations, unsupported uses and unavailable [module evidence](../crates/lintpile-syntax/src/python_bindings.rs) cannot satisfy either guard. Omit both for ordinary syntax matching.

## Rule or test?

If a test walks the checkout looking for violations, ask what evidence it needs. A rule can check a forbidden import from source. A test should still prove the [configured rule](development.md#check-lintpiles-own-policy) fires in a rule pack and stays quiet in an allowed crate. A clean checkout alone cannot prove the rule ran.

Prefer an existing analyzer or project rule. Keep one-off repository conventions local: the [guide index check](../scripts/check_guide_index.py) checks the real links in CI; its [tests](../scripts/test_guide_index.py) use temporary guides with valid and broken links. When moving policy out of a test, keep the check in verification and try a deliberate violation through the real entry point.

Look for these checks in other projects' tests too. For example, a game test might require every sprite state on the selected layer. A complete export can support a name lookup, but a state on another layer must not count. Keep the engine test for runtime layer selection unless the analyzer has equivalent evidence.

## Decide what to reuse

For a substantial rule, name the fact you need and check the [capability inventory](architecture.md#capability-inventory) for a reader, context or test that supplies it. Can you [isolate and test it](architecture.md#compose-and-test-a-local-fact) even if this is its first use? Which other check might need it? What would make its decision wrong here? A sentence in the existing PR or research note is enough. For example:

- **Reuse:** Use the workspace snapshot to read a manifest. Opening the working file instead could mix an unstaged edit into an index check.
- **Extract:** If two checks need the same bounded spelling edits, compare candidate pairs and exact diagnostics before and after extracting the edit generator. Keep reporting local: two declared names a letter apart can merit a sibling-name hint, but a read of a declared state key is not an unresolved read.
- **Defer:** Keep a version exception in its format reader. Revisit if a second reader needs the same interpretation of those bytes.

Share [distinguishing examples](rule-testing-strategy.md#compare-checks-that-ask-the-same-question) first when the contracts differ. A second consumer is a reason to compare, not a requirement to build a framework.

### Native rules over typed inputs

Use [`lintpile_core::Rule<I>`](../crates/lintpile-core/src/authoring.rs) to describe an individual native check. `I` is the evidence the check needs, not an engine interface. It can be `FileContext`, `WorkspaceContext`, a slice of declarations or a pack's own graph. No event sequence is required. [The release example](../crates/lintpile-core/examples/release_plan.rs) adds a protocol **inside** a file rule when order does matter.

```rust
let menu = Rule::new(
    RuleMetadata::new("studio", "studio/menu", "Missing menu", "Require a menu scene", Severity::Warning),
    |names: &[String], out| {
        if !names.iter().any(|name| name == "Menu") {
            out.report(Location::file("scenes"), "Add Menu");
        }
    },
);
```

1. Construct the rule once. Set optional metadata such as `requires`, `confidence` and `fixable` before construction. Include `rule.metadata().clone()` in the pack's `Linter::rules`. `report` supplies identity and defaults. Add related locations, a hint, an occurrence severity or a proposed fix on the returned finding. A non-fixable declaration refuses a fix. The engine still applies overrides and validates edits.
2. In the pack, select applicable paths. Use `rule.enabled(config)` for input requirements. Call `rule.evaluate(config, || Some(ctx), &mut result)` for a borrowed context. For checks with the same input and scope, use `Rule::evaluate_all(&rules, config, load, &mut result)`. The loader runs at most once, only when some rule is enabled. It can return owned data, such as a `Vec<String>` for the rule above. Keep distinct requirements in separate groups.
3. Return `Some(empty)` for a verified empty inventory, `None` for missing required evidence. Inside the callback call `out.incomplete()` for partial evidence. Return the accumulated `WorkspaceAnalysis` from `analyze_workspace`. The file hook returns diagnostics only: declare required file inputs separately via `file_input` or `expects_source`. Do not drop a partial inventory into that hook.

See the [downstream pack](../crates/lintpile-engine/tests/authoring.rs) for two checks sharing one scene list and an independent file check. Run `mise exec -- cargo test -p lintpile-engine --test authoring`. This is an opt-in Rust API, not a new registry or YAML syntax.

### Share typed analysis providers

If all rules need the same input, use `Rule::evaluate_all` with one loader. If one rule needs a list and another needs an index over that list, give the rules [providers](../crates/lintpile-core/src/provider.rs) instead. A provider computes on first request and keeps its value **and coverage**, including failure. Sharing requires the same instance, not just the same type.

1. Inside one local analysis, construct `Provider::new(|inputs| ...)` over supplied data. Return `Some(value)` for usable facts, including a verified empty collection. Call `inputs.incomplete()` for gaps in that value. Return `None` for unavailable evidence.
2. To derive a fact, borrow an earlier provider with `let rows = inputs.request(&markers)?;`. The `?` stops on failure. A successful projection still inherits partial coverage. Even a fallback after a failed request cannot restore it. Decide applicability **before** requesting a prerequisite.
3. Give each rule access to the same providers. Inside the callback, `let Some(index) = out.request(&level.index) else { return };` borrows a fact and propagates gaps to the workspace analysis. Report proven matches from `index.value`. Require `index.inventory == Inventory::Complete` before inferring absence. An unrelated complete provider stays complete even if another request made the overall analysis partial.

Run `mise exec -- cargo run -p lintpile-core --example providers` for [two level rules](../crates/lintpile-core/examples/providers.rs). Disabling the duplicate check skips the index. A malformed line still permits reporting two observed copies of a marker, but not a missing spawn point.

Build an acyclic set of providers per input and configuration. Each uses a local `LazyCell` with a boxed initializer, so prefer one per shared analysis rather than one per syntax node. Do not reenter a provider during initialization or reuse it after an edit. This is not a parallel workspace pass, a disk cache or an input discovery mechanism. Keep required source declarations and snapshot selection with the pack and engine.

### Compose native conditions

A condition is a function from a shared input to `Coverage<Hit, Miss>`. Pass a reference (or a copyable key or tuple) so checks can borrow exact evidence. `Covered` proves a match, `Missing` rules it out and `Unknown` means neither is proved. Use [`condition`](../crates/lintpile-core/src/condition.rs) to build a reusable check **before** evaluating it. Use `Coverage::and` and `Coverage::or` directly if you already have both results.

- `and(a, b)` keeps both witnesses or the first blocker. It skips `b` when `a` rules out the match. Both checks use the same miss type.
- `or(a, b)` takes the first match, skipping `b` on success. Both alternatives return the same evidence types. An unknown first result still needs the independent second check in both operations.
- `then(a, next)` calls `next(input, witness)` only if `a` matched. Return the original witness alongside the new one if you need both sites. The miss type stays the same.
- `not(exemption)` swaps match and miss evidence, leaving uncertainty alone. For example, `not(or(subtitles, transcript))` matches only when both alternatives are known absent. If subtitles are unknown but a transcript exists, the exclusion is settled.

Call `out.matched(check(input))` on the **final** result inside `Rule::new`. It returns `Some(witness)` for a match and `None` otherwise, marking the inventory partial only for `Unknown`. Calling it on each operand would mark the transcript example partial too early. Checks do not cache results or acquire inputs.

Run `mise exec -- cargo run -p lintpile-core --example conditions` for [shipping preload and dialogue policies](../crates/lintpile-core/examples/conditions.rs). The example supplies resolved facts, not a game file parser or built-in rules.

### Reuse a whole-file parse

If the caller already has a root, use it. Otherwise, after deciding that a
check needs syntax, request `ctx.parse(lintpile_syntax::FileGrammar(lang))`.
Use `tree.root()` on the returned tree. The [grammar adapter](../crates/lintpile-syntax/src/file.rs)
does not infer the language, reject recovered syntax or decide what a comment
means. Missing text returns `None`; a valid tree with no matches is different.

Construct each snapshot with `FileContext::from_bytes` or `from_bytes_with_meta`,
not a struct literal. The context now has one private, lazy [syntax slot](../crates/lintpile-core/src/syntax.rs).
Its first parser owns the slot. A different parser, grammar, option or source
gets a separate tree without replacing the first. Clones start empty. Drop
the context after the file pass to release the tree. For projected text,
proposed fixes or an independent oracle, parse separately.

In a stock check, suppression comments, path examples and the YAML/CST pass
can all request one parse. Count `lintpile::ast_parse` spans with `--trace-perf`
for these requests, not for every parser in the process. A warm diagnostic
cache hit bypasses these requests altogether.

### Reuse file bytes in a workspace check

If a workspace check would reopen selected files, return a fresh `WorkspacePass` from `Linter::workspace_pass` for that run. Skip it when disabled. The engine calls `observe` concurrently for selected regular files it loaded, even on file-cache hits. An empty slice is a real empty file. Oversized files, links and unselected companions get no callback. Keep compact facts keyed by the exact relative path, including parse failures, rather than saving the bytes. Apply the same format limits on either path.

`finish` consumes the pass with the workspace context in place of `analyze_workspace`. Use the supplied filesystem for required facts that were not observed. For example, an oversized Unreal package can still supply a bounded header. A pack's custom `analyze_workspace_changes` result takes precedence: do not rely on `finish` for side effects. Direct calls to `analyze_workspace` outside the engine do not run this optimization.

### Adding a file rule to an existing pass

In the files pack, add one Rust file directly to the pass that provides the evidence you need. Declare `RULE` and its callback together. The declaration registers the rule and binds the diagnostic ID and defaults. Use `report.file` or `report.at` and add a hint or edit only when justified.

- [Metadata](../crates/lintpile-files/src/native/metadata/10_size.rs) receives file metadata and configuration, never content.
- [Encoding](../crates/lintpile-files/src/native/encoding/10_bom.rs) receives bytes and whether decoding succeeded. These checks share the Unreal localization exemption. The pass requests bytes even for binary localization candidates, but only checks without explicit ID overrides need the shared recognition result.
- [Text](../crates/lintpile-files/src/native/text/20_conflicts.rs) requires decoded text. See [adding rules](development.md#adding-rules-and-standalone-linters) for the available callbacks and formatting steps.

Test the [pack with independent expectations](../crates/lintpile-files/src/coverage_tests.rs) and the [shipped route](../crates/lintpile-cli/tests/regression/required_inputs.rs). Name any findings that should remain when input is unavailable. A size warning doesn't prove the encoding check ran. These declarations are private to the files pack, not a requirement for other packs.

### Follow imports to a declaration

Use [`symbols::resolve`](../crates/lintpile-core/src/symbols.rs) when an import can rename a declaration and another file can re-export it. Build one map of `Scope` records per snapshot and configuration. Give each scope a unique identity. Supply all introductions in a layer, including duplicates, with source locations. Use separate keys for distinct namespaces such as types and values.

1. At a use, pass its ordered visibility layers, innermost first. A complete layer with no such name permits fallback. A local declaration, conflict or uninspected layer stops the search.
2. `Binding::Import` names a specific export scope and original name. Lookup follows that pair, not the spelling in the caller. A broken import never falls back to a similarly named outer declaration.
3. Match the identity in `Resolution::Found`, not just the final identifier. Keep the use as the primary site and attach the ordered imports and declaration as related evidence. Handle missing names, conflicts, cycles and unknown coverage explicitly.

Run `mise exec -- cargo run -p lintpile-syntax --example imported_symbols` for [two SDK policies](../crates/lintpile-syntax/examples/imported_symbols.rs). The [controls](../crates/lintpile-syntax/tests/imported_symbols.rs) redirect only the re-export while the caller stays byte-identical. The example accepts a closed set of Python stubs and simple absolute imports. It does not run Python or discover installed packages.

The adapter owns module selection, visibility at the use, name normalization and legal overloads. Reuse [Python bindings](architecture.md#capability-inventory) for lexical questions in a single Python tree. Use the [provider index](architecture.md#resolve-a-reference) for unordered provider uniqueness. Declaration identity alone does not establish a runtime receiver, value or dispatch target.

### Check every arrival at a use or exit

Use [`ConditionalGraph::flow_from`](../crates/lintpile-core/src/graph/flow.rs) when the last operation matters. Two branches may each validate a packet without either validation lying on every path. Conversely, a validation before both branches is not enough if one branch then rewrites the packet.

1. Represent program points as nodes and confirmed operations as edges. Split success from failure. Use a concrete target or distinct context nodes for correlated choices. Supply effective exits **after** cleanup, not a return still pending through `finally`.
2. Choose a fact about one resolved subject and its state on entry. Return `Effect::Preserve` or `Effect::Set` for each operation. For example, validation establishes `Fact::Holds`, rewriting sets `Fact::Absent` and an opaque write sets `Fact::Unknown`. Unknown effects assume a confirmed successor. For missing control flow, mark the graph partial instead.
3. Ask `at` about each use or exit. `Guaranteed` requires at least one arrival. `Bypass` carries a shortest confirmed sequence of source edges, possibly empty at entry. Neither `Unreachable` nor `Unknown` proves the guard ran. Propagate partial `inventory_at` even when another path proves a bypass.

The walk visits each point at most once per fact state, including loops back to entry. It checks finite arrivals, not eventual termination. It does not infer branch feasibility, aliasing or exception handling. Do not join incompatible contexts or combine different handles into one fact.

Run `mise exec -- cargo run -p lintpile-core --example control_flow` for [packet validation and render-target cleanup](../crates/lintpile-core/examples/control_flow.rs). The [tests](../crates/lintpile-core/tests/control_flow.rs) vary the two policies independently on the same graph.

### Trace a Rust call chain

Call [`WrittenCalls::collect`](../crates/lintpile-syntax/src/rust_calls.rs) once on the Rust file root. Use `paths_from("Pack::check_file")` once per entry point, then query `witness` for each destination of interest. A missing or ambiguous root returns `None`. A covered path retains the original callee byte range at every step, including calls through `self` and `Self`. A game rule can use the same operation to trace a frame callback to a renderer flush.

For the opposite question, call `paths_to("renderer::flush")` once and iterate `reached()` for all confirmed direct and transitive callers. A written target need not have a local body. If the spelling was not recorded, `paths_to` returns `None`, not proof that the call is impossible.

The [repository check](../crates/lintpile-cli/examples/callback_inputs.rs) in `mise run vet` starts at the four entry modules' written `Linter` methods. Setup can call `SmellsLinter::load_from_dirs` → `load_with_builtins` → `load_configured` → `lintpile_core::rule_sources::layers`. A callback reaching that same loader needs review. Keep the separate forbidden-import check: it can catch direct references outside this graph.

These are possible **written** chains, not ordered execution or Rust name resolution. Check shadowing, imports and active configuration separately. Closure bodies count even if deferred. Only top-level functions and methods on simple named types supply bodies. Macros, indirect receivers, ambiguous definitions and external calls can leave coverage partial. Keep known chains but never turn `Unknown` into proof of isolation.

### Inspect one Rust child command

Pass the `status()`, `output()` or `spawn()` call to [`CommandSite::from_node`](../crates/lintpile-syntax/src/rust_command.rs). Establish the standard builder binding and active code separately. Use `program`, zero-based `arguments` and the last `directory` expression with their original byte ranges. The helper combines `arg` and explicit `args([...])` arrays. A computed argument still occupies a slot; `plain` returns no literal for it. A delegated builder, computed environment key or unknown argument count makes the site unavailable.

Query `environment` with the target's key comparison. The last applicable set, removal or clear wins. Inheritance says nothing about whether the parent actually supplied the variable. An override does not prove the destination is isolated.

Run `mise exec -- cargo run --locked -p lintpile-syntax --example commands`. The [two fixture policies](../crates/lintpile-syntax/examples/commands.rs) share one traversal: the init check needs a known temporary directory, but changing directory cannot scope a global configuration write. Neither executes the command. Keep the [project matcher](../crates/lintpile-cli/rules/project/git-fixture-env.yaml) for temporary-root binding, local runners and relaunch controls. The native example assumes a known fixture rather than inferring those facts.

### Identify a file

Ask for the least expensive fact that can settle the decision. The tiers share the selected snapshot; they are not mandatory passes over every file.

1. **Name and mode:** use [`file_id`](../crates/lintpile-core/src/file_id.rs) for name and suffix evidence and `ctx.metadata` for the captured mode. For example, `SourceSuffix::from_path(&ctx.rel_path)` returns a candidate, not a language guarantee. An executable bit is not a shebang.
2. **Byte evidence:** `ctx.format_hint()` examines at most 8 KiB on demand. `Format::Probed` retains matched range and extent, `UnrealPackage` gives the tag's byte order, and `Catalog` gives a generic signature. Never use a match as proof of validity. With a supplied prefix rather than a context, call `lintpile_formats::identify(prefix, total)`.
3. **Text and grammar:** require `ctx.text()` for text spans. The engine uses `content_inspector` and a full UTF-8 decode independently of the filename. For encoding advice use `file_id::EncodingHint::for_undecoded(bytes)` on complete undecodable input. For a parser use [`lintpile_syntax::language::detect_ast_lang`](../crates/lintpile-syntax/src/language.rs), which handles extensionless interpreters, Tiled XML and target-sensitive C headers. Use `path_language` only for path evidence without bytes.

### Inspect an asset prefix

Call [`lintpile_formats::probe`](../crates/lintpile-formats/src/lib.rs) on
bytes already supplied by the snapshot. Pass `None` for unavailable bytes,
`Some(&[])` for a zero-byte sample and `Some(0)` as the total only for a known
empty file. A sample can be shorter than the object. Never infer the total
from the read budget or substitute checkout metadata for a staged blob.

`range()` covers the signature, not the whole sample. With a known total and
PNG signature plus IHDR marker, `extent()` follows complete chunk headers in
the prefix, skipping payloads and CRCs by their declared lengths until IEND
or an incomplete header. For example, an IDAT declaring 2,130 data bytes at
offset 33 needs at least 2,175 bytes through its CRC. A 64-byte file is too
short; the same prefix of a 2,187-byte file does not prove truncation.

`MeetsMinimum` does not establish chunk order, CRC correctness, a present
trailer or decodability. A Git LFS version line does not validate the pointer
or tell you what the hydrated bytes contain.

- The [staged Git rule](../crates/lintpile-files/src/git_text.rs) still needs
  the PNG signature **and** the first chunk marker, or their LF-normalized form.
  It does not request more than the existing 16 bytes.
- The [loose asset example](../crates/lintpile-formats/examples/loose_assets.rs)
  separates a suffix-selected image loader from an extent check. Skip both for
  raw buffers and processed outputs. A matching prefix inside a glTF buffer
  neither establishes an image role nor authorizes a rename.

The [plugin example](../crates/lintpile-formats/examples/plugin.rs) asks two
more specific questions without changing signature detection:

- `basic_lfs_pointer` needs the entire [Git LFS pointer](https://github.com/git-lfs/git-lfs/blob/v3.8.1/docs/spec.md#the-pointer),
  not the payload. It accepts the three-line v1 form with a lowercase SHA-256
  ID and a positive size through `i64::MAX`. The same pointer can be expected
  in the index and block an import. A gap, including an unsupported extension,
  proves neither hydration nor damage. Verify payload identity separately.
- `pe_extent` assumes the caller expects a [Windows PE image](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format).
  It follows the DOS offset and PE signature, then uses the declared optional
  header size and section count (1–96) to locate the PE32 or PE32+ section
  table. It compares nonempty raw section ends with the object length, not
  virtual memory sizes. A missing header outside the sample is insufficient
  evidence unless its end is already past the known file length. A fitting
  table and sections do not prove loadability or trust.

### Check integer bounds together

Use [`constraints::solve`](../crates/lintpile-core/src/constraints.rs) when the values are not known yet. For example, can a clip start at or after frame 4, hit by frame 15 and leave at least 12 frames between those events? Any two requirements fit. Together they do not.

Pass `(Bound, evidence)` pairs in stable order. `Minimum` and `Maximum` are inclusive. Write a minimum gap of 12 as `Difference { left: start, right: hit, limit: -12 }`, meaning `start - hit <= -12`. Use resolved identities and a common integer unit. Add explicit domain bounds if the format restricts the values.

- `Covered` gives one assignment. It does not mean every assignment works.
- `Missing` gives one conflicting cycle with the original evidence for each bound. This still proves a conflict if more required bounds are missing from the inventory.
- `Unknown` is not a pass. Call `out.incomplete()` for incomplete inputs, even when reporting an independent contradiction.

Solve small groups separately. Never combine alternative configurations as simultaneous requirements. For a supplied set of concrete cases use `coverage::compare` instead. The solver does not handle products, arbitrary sums, floating point or disjunctions.

Run `mise exec -- cargo run -p lintpile-core --example constraints` for [animation timing and downhill water channels](../crates/lintpile-core/examples/constraints.rs). The [tests](../crates/lintpile-core/tests/constraints.rs) check both one-frame boundaries and which channels belong to the conflicting loop.

### Follow a value through assignments and helpers

Use [`lintpile_core::values::Values<K, V>`](../crates/lintpile-core/src/values.rs) when a rule needs the value at a use, not just the visible declaration. The pack supplies stable binding identities and ordered writes on one known path. For example, after `saved = key; key = 'jump'`, the earlier literal still reaches `saved`. Its original span can be the fact `V`.

- Start a fresh frame per scope or path. Use different keys for shadowed declarations. `set` writes a fact. `copy_from` snapshots the current fact, including an unknown value. Use `alias` only for proven shared storage: a later write through either reference changes both views. A Python string assignment is a copy of the binding value, not a storage alias.
- `invalidate` forgets a fact through all aliases after an uncertain write. If the possible storage is not bounded, discard the frame. This operation does not resolve names, merge branches or model arbitrary object mutation.
- For a fixed positional helper, `Values::parameters` seeds symbolic values from ordered declarations. Apply the body's supported assignments, then ask `forwarding` about the operand actually supplied to the target. `select` maps that operand back to a caller argument with exact arity. Keep the declaration and use sites for related evidence. Rebuild on body or binding changes. Never guess from a helper's name.

Run `mise exec -- cargo run -p lintpile-smells --example forwarded_values`. The [example](../crates/lintpile-smells/examples/forwarded_values.rs) parses one closed Python module for two `Rule` consumers. Only the second argument reaches `press`, so it reports `studio/action` on the saved typo, not the new value. The flag rule highlights just the content rather than the quoted token. The [controls](../crates/lintpile-smells/tests/forwarded_values.rs) reverse the forwarded position and reject unsupported bindings, argument forms and recovered syntax. The example assumes host-provided target APIs and is not an expansion of stock script checks.

### Ordered helper effects

A helper may update a writer successfully without changing the caller's writer. That same invocation can still warm a shared read. Run `mise exec -- cargo run --locked -p lintpile-syntax --example helper_effects`. In the [C++ example](../crates/lintpile-syntax/examples/helper_effects.rs), `prime` takes the writer by value and `publish` by reference. Both pass it by reference to `encode`. Only `publish` updates the caller's output.

Use [`lintpile_core::effects`](../crates/lintpile-core/src/effects.rs) when a single forwarded argument isn't enough:

1. Supply one `Summary` per resolved function on one supported path. Use stable binding IDs and ordered operations. `Shared` selects the actual storage. `Snapshot` starts an independent value at entry. Choose by the contract of the modeled object, not just the language's parameter syntax.
2. Record a `Read` into a new local, `Save` a snapshot, `Assign` a whole value into existing storage or `Write` an independent replacement. `Call` supplies positional arguments and can capture a by-value return. Preserve repeated actuals: [saving tint into the tint itself](../crates/lintpile-core/tests/effects.rs) cannot protect the old value from a later overwrite.
3. Call `apply` with the entry point, caller storage IDs and a work budget. Inspect `events()` for all explicit effects and call sites. Use `output` or `returned` for the value that survives. `Origin::Event(i)` points into that trace, through copies and writebacks. It identifies the read or replacement, not the last transfer. A cached read identifies a slot use, not a fresh observation. Feed even private uses to [first-use attribution](#coverage-across-legal-cases) in the supplied schedule, as in the [two-job test](../crates/lintpile-syntax/tests/helper_effects.rs).

The [C++ definition view](../crates/lintpile-syntax/src/cpp_receivers.rs) recognizes member sites or one bare call forwarding named parameters. The example supplies a closed API and rejects branches. Rebuild summaries after input, path or target changes. Mark unresolved effects partial. Missing targets, incomplete paths, bad bindings or arity, recursion and budget exhaustion return uncertainty, never a clean prefix. This is not a solver for arbitrary control flow, escaping references or merges. Prefer [a positional projection](#follow-a-value-through-assignments-and-helpers) for just one forwarded value.

### Copies and writeback

A getter returns a shallow copy of an inventory array. `copy[0].Damage()` changes the original item. `copy[0] = next` changes only the copied slot. To check a later read, first decide whether it observes the slot, the item it points to **now**, or an item saved earlier.

Use [`lintpile_core::writeback::observe`](../crates/lintpile-core/src/writeback.rs) on one resolved path. Unlike [whole-value helper effects](#ordered-helper-effects), this operation can follow a link through a copied slot or combine independent contributions at a writeback. It does not resolve calls.

1. Project just the state in question. Give each distinct storage root a key (`Root`), each new binding a fresh key and each step a site such as a source span. Use `Plain` for a field, `Link(key)` for a slot pointing to already known storage, or `Set` for independent additions. Don't assign separate roots to possible aliases.
2. `Bind` a borrow or a copy (ordinary, defensive or container), or follow a link with `Dereference`. Copies duplicate the selected slot. A dereference captures the target at that step. Dereference again after a slot replacement to inspect the new item.
3. Supply proven `Write` replacements, `Insert` additions and `Transfer` operations. `Replace` discards the destination's previous content. `Union` keeps contributions from both sets. Do not use it to model deletions, conflicting keys or arbitrary merge functions.
4. Stop the input at the read. Pass `observe` the ordered steps, observed key, inventory and step budget. Inspect each event's `storage` for where it landed and `contributes` for whether the read gets content from it. This tracks origins, not value differences or whether a redundant transfer was necessary. A borrow selects storage but supplies no content itself.

Run `mise exec -- cargo run --locked -p lintpile-core --example writeback`. The [two checks](../crates/lintpile-core/examples/writeback.rs) ask whether a slot replacement was lost and which new atlas labels disappeared. Replacing the manifest with a snapshot can publish a helper's label while erasing another edit. The [controls](../crates/lintpile-core/tests/writeback.rs) also cover a reference to a copy, a proxy and a later overwrite.

Supply complete evidence for the selected path and target, including the mutation contract. Unresolved destinations, possible escapes or opaque effects require `Inventory::Partial`, not a guessed update or a skipped step. An incomplete path, missing binding, incompatible operation or exhausted budget yields no conclusion. This is not heap inference or advice to change a copy into a reference.

### Correlated paths to effective exits

A drawing helper changes the tint and acquires a target. Its `finally` assigns white and releases the target. That satisfies the ownership contract but loses a caller's blue tint. Run `mise exec -- cargo run --locked -p lintpile-syntax --example cleanup` to see both policies vary independently on the same four paths.

Use [`lintpile_core::exits::analyze`](../crates/lintpile-core/src/exits.rs) on a small, resolved, acyclic graph:

1. Supply node indices, entry values and a visit budget. Reuse a `Test` flag only for the same immutable choice. Distinct flags must be independent. Resolve storage aliases first. `Set` copies a whole value; `Acquire` needs a fresh identity. Use `Opaque` for unknown effects or successors, even if a call names a different object. See the [fallback writer](../crates/lintpile-core/tests/exits.rs) for combining paths with [helper effects](#ordered-helper-effects).
2. Route `Return` and `Throw` through their enclosing cleanups to `End`. A return captures its value **before** cleanup. Clearing a local later doesn't revoke it. A throw replaces it, skipping the rest of that cleanup but not outer ones. The [C# example](../crates/lintpile-syntax/examples/cleanup.rs) supplies these edges for one synthetic method body with fixed slots, flags and call contracts. No implicit exceptions, catches or general C# resolution.
3. Read each exit's choices, node path, effective site and outcome together. Compare `value` with the input for preservation. For ownership, check the lifetime of each acquired identity. Under the [tested handoff contract](../crates/lintpile-syntax/tests/cleanup.rs), a live target delivered to the caller transfers; a live target lost on a replacement throw leaks. Returning a released target is a different failure.

Path counts can grow exponentially. Visits to shared suffixes count again. The first gap identifies missing evidence, including cycles, exhausted budgets and the limits of 128 input slots and 128 nodes per path. Keep confirmed counterexamples from completed paths. Do not claim safety with partial inventory or when the adapter omitted alternatives.

### Check a projection

Can two inputs look identical to the reader but require different answers? Use [`distinctions::preserves`](../crates/lintpile-core/src/distinctions.rs) for one decision on one target. Supply a map keyed by stable case ID. For each reachable case return `Some((all_reader_inputs, required_answer))`. Compute the required answer from the original evidence, not the projection. Include side information the reader can use. Exclude proven impossible cases; return `None` for uncertain reachability, unresolved bindings or missing observations.

- `Missing` gives the shared observation and two IDs with incompatible answers. Omitted **cases** (`Inventory::Partial`) do not erase this witness. Omitted **reader inputs** could invalidate it.
- `Covered` requires a nonempty exhaustive domain without gaps. It proves the decision is possible, not that the reader implements it correctly. Otherwise, without a witness, expect `Unknown`.

The [descriptor model](../crates/lintpile-runner/tests/descriptor_decision.rs) distinguishes permission to infer a unique project from a confirmed sighting. The [package example](../crates/lintpile-unreal/tests/package_decision.rs) uses the package key converter: keeping the last path preserves an explicit precedence decision but can hide a second provider. These tests supply the cases, not source recognition or runtime mount discovery.

Use the fixed query for one representation (one stored case per distinct observation). Use the pair search below when choosing between alternative field sets.

### Distinguish checkpoints

A save stores the phase of two switches (A XOR B). That can preserve the outcome of using a vault even though neither switch is saved. Add a command that inspects A and the same save can lose information. From 00 and 11, entering then inspecting yields different outputs. No change to the saved bytes is necessary to introduce this defect.

Use [`distinctions::agreement`](../crates/lintpile-core/src/distinctions.rs) to search for a continuation instead of replaying one fixed tape. Declare the future commands, deterministic state and required observations independently of the encoding. Emit an output and its source on **every** legal transition, even a self-loop. Model observable rejection as an output. `Illegal` excludes a command from the common language; `Unknown` leaves a gap.

- `Missing` carries both traces, including the first differing output. Breadth-first search breaks ties by input order. `UpperBound` means the witness is real but an unexplored shorter one may exist.
- `Covered` requires closed exploration. Supply partial alphabet coverage for missing commands. Unresolved searches return `Unknown`, never success by depth cutoff. Limits: 32 commands, 1,024 state pairs and 128 steps per trace.
- Pass the pair comparison to `distinctions::analyze` with reachable checkpoints, their inventory coverage and exact candidate facts. Every sufficient set must include a differing fact for each conflicting pair. Keep derived facts as candidates. Partial checkpoints or unresolved pairs retain known conflicts without certifying alternatives.

The query tries subsets directly (at most 16 checkpoints and 12 facts). It returns all inclusion-minimal sets or reports an output limit above 128 answers, not a cheapest encoding. No conflicts need no fields; a conflict with no differing facts has no solution. Verify the actual restore separately. Never remove fields based on one observer.

Run `mise exec -- cargo run --locked -p lintpile-core --example distinctions` for the [vault and incremental catalog examples](../crates/lintpile-core/examples/distinctions.rs). With two catalogs, a fixed query can agree even though toggling one key and querying again distinguishes the checkpoints. Only include edits the consumer actually permits.

### Ordered events per identity

Use [`lintpile_core::protocol::Rule`](../crates/lintpile-core/src/protocol.rs) when an event is valid only after another event **for the same key**. A release plan can verify `game`, change it, verify `tools` and then publish `game` without rechecking it. Neither a local pattern nor a single “verified” flag captures that error.

Run `mise exec -- cargo run -p lintpile-core --example release_plan` to see `game: verify again after changes`. The [example pass](../crates/lintpile-core/examples/release_plan.rs) points at publication and relates the latest change. It is not a stock check.

1. Define the event, state and violation types. Write `transition` and `unfinished`. `Enter` saves the current evidence, `Stay` keeps the old evidence and `Complete` releases the key. `Reject` reports without accepting the event. The [game effect rule](../crates/lintpile-core/tests/protocol.rs) uses that distinction to point repeated starts back to the original start.
2. Call `start` once per independent scope. Feed each trace from the pack's existing pass with `observe(key, event, span)`. Translate returned violations into diagnostics in the pack. Use a composite key when receivers can reuse the same operation ID.
3. Call `finish` only at a known end. For a gap affecting one key, `invalidate` it until a proven reset. For an unknown set of affected keys, stop the trace. Preserve proven findings and report incomplete coverage separately. Never infer execution order from the order of branches in a source file.

For a single local predicate, use a function instead. A trace retains one state and evidence per active key plus a marker for each invalidated key. It does not schedule a scan or register an ID.

### Follow one selected statement path

Use [`selected_path::walk`](../crates/lintpile-syntax/src/selected_path.rs)
on a validated block when a rule already knows which branch runs. The rule
supplies an event type and classifies each statement in execution order:

- `Preserve` needs evidence the operation leaves the tracked facts intact.
- `Emit(event)` records an observation. `Enter(block)` visits only the
  selected nested body before resuming the enclosing sequence.
- `Return` ends the current invocation. `None` stops before an unknown effect or
  successor, retaining earlier events and the gap span. Never apply end
  checks to an incomplete path.

For a resolved setup call, use `selected_path::follow` on the callee and
`Step::Apply` at the call site. This appends the callee events in execution
order. Only a normal return or fallthrough resumes the caller. Use `Step::Fail`
for a propagated failure, not an error value the caller may handle. `follow`
distinguishes `Stop::Failed` from `Stop::Unknown`. Both preserve the prefix.
Bound expansion in the adapter. This operation neither binds arguments nor
tracks storage aliases; see [ordered helper effects](#ordered-helper-effects)
for value transfers.

The adapter owns name resolution, operand effects and stable choices. An
assignment to a local integer and a property setter need not have the same
classification. For joins or revisited statements use the [control-flow
queries](#check-every-arrival-at-a-use-or-exit), not a sequence of guessed
branches. Keep an inventory of possible sites separate from ordered events.

### Check a Python command against its stdout consumer

A build exporter can print a human summary or return one JSON document. The
[stdout example](../crates/lintpile-cli/examples/stdout_contracts.rs) checks
one declared invocation without importing or running the file. It is not
part of `lintpile check`. Save this example as `export.py`:

```python
import json, sys

def emit(row, machine):
    if not machine:
        print('Exported assets')
        return
    print('ready', file=sys.stderr)
    print(json.dumps(row))
```

```sh
mise exec -- cargo run --locked -p lintpile-cli --example stdout_contracts -- json export.py emit machine=true
```

This passes. Append `--merge-stderr` to model a launcher combining the
streams. Now `ready` competes with the document. The warning relates the
two calls on the selected path, not the unreachable human summary. The
report shows the supplied parameter values and routing. Merging models
membership, not OS buffering or arrival order. Don't select a JSON contract
for the human invocation or infer one from a pipe.

- `json` requires exactly one value, ignoring JSON whitespace. A second
  serialized value is a conflict even if a streaming parser accepts both.
- Substitute `mcp-stdio` for an [MCP stdio](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)
  producer. Blank lines, text and literal JSON without the JSON-RPC 2.0 marker
  trigger warnings. Multiple messages are allowed. This is a framing check:
  it cannot establish the identity or schema of serialized data, and the
  marker alone does not prove a valid message.
- Exit 0 means no warning on the modeled trace, 1 means warning, 2 means
  incomplete analysis or invocation error. `trace_complete` concerns only
  the supported path and framing. Keep prefix findings. `reason` distinguishes
  `entry_unavailable` (including parse failures) from `unsupported_statement`,
  a JSON `fragment` or `multiline_possible`. Inspect `stopped_at` for a site
  when available.

`recognized_sites` lists supported spellings in the entry and expanded helper,
including nested definitions and excluded branches. `reached` lists writes on
the selected path before routing and framing checks. Both use original UTF-8
byte spans. Only reached writes can trigger a finding. Neither list counts
unrecognized writers.

The example follows at most one synchronous, zero-argument setup call per
path. `setup_call` locates the caller statement. For example, replace
`print(json.dumps(row))` with `row = load()` followed by the same print and
add this module function:

```python
def load():
    print('loading')
    return 1
```

With separate streams the warning now points to `loading` and relates the
caller’s JSON writer, even when `load` is defined later. Assume module setup
has completed and names have not been dynamically replaced. Ambiguous,
decorated and generator helpers do not qualify.

The [trace adapter](../crates/lintpile-syntax/src/python_output.rs) follows
one undecorated module function, explicit Boolean parameters, simple `if`
branches and early returns. Use plain `print`, simple unescaped literals,
`json.dumps(name)` and optional `file=sys.stdout` or `file=sys.stderr` with
direct module imports. Plain docstrings do not stop the path. A literal
Boolean `sort_keys` or integer `indent` is supported as the sole option.

For Rust, save this as `export.rs` and substitute it for `export.py` above:

```rust
fn emit(row: u32, machine: bool) -> serde_json::Result<()> {
    if machine {
        eprintln!("ready");
        println!("{}", serde_json::to_string(&row)?);
    } else {
        println!("Exported assets");
    }
    Ok(())
}
```

The [Rust adapter](../crates/lintpile-syntax/src/rust_output.rs) uses the
same path operation and output policies. Supply a top-level function with
immutable Boolean choices. Establish that the code is active, that `println!`,
`eprintln!`, `Ok` and `serde_json` mean the standard APIs shown, and that
drops have no output effects. This is not macro expansion or type resolution.
Use `let row = self::load();` for a module helper returning a scalar, not a
bare name that could refer to a local. For `self::load()?`, assume standard
`Result` constructors and inert error conversion. An explicit `Ok(1)` resumes
the caller. `Err(1)` stops the success check with `reason: setup_failed` and
exit 2, not a missing-document warning. Opaque payloads stay partial.
`to_string_pretty` and Python `indent` can span lines: don't certify MCP
framing from them. Further calls, loops, other destinations and unknown flags
can stop analysis. Use UTF-8 files up to 1 MiB. Assume normal builtins,
standard modules, plain JSON-compatible data, complete lines and successful
writes. Literal parsing uses `serde_json` limits. Startup, children, dynamic
rebinding and runtime failures are outside this model. Separately capture a
trusted command's exit status and both streams and test the actual receiver.

### Find a safe release route

If a producer must publish both formats before a reader switches, a precedence edge can express that order. When alternative versions or cyclic references leave several possible routes, use [`graph::transitions::Model::minimum`](../crates/lintpile-core/src/graph/transitions.rs). Run `mise exec -- cargo run --locked -p lintpile-core --example transitions` for [a catalog rename and a dual-output producer](../crates/lintpile-core/examples/transitions.rs).

- Fix one target and all readers that can still see the data. Each state is an array of versions in stable component order. Supply compatibility facts, not diagnostics: `Covered(())` for established compatibility, `Missing(site)` for a proven violation (one deterministic witness suffices), `Unknown` otherwise. Include pinned readers even after a new consumer ships.
- Declare legal directed steps and their source sites. Count coordinates that change, not numeric version distance. A step must be indivisible to observers. Model exposed intermediate combinations explicitly, not as an atomic jump. Conversely an immutable manifest swap can be one selector change if readers cannot mix manifests. Use `Inventory::Partial` for gaps in possible versions or moves; never infer completeness from visible files.
- `Covered` gives one route, not permission to apply arbitrary orders. At the next smaller width, even allowing unknown compatibility, every step out of the reachable set is too wide or enters a blocked state. Inspect those destinations for offending references and the move table for wider steps. `Missing` gives the same proof at full width. `Unknown` certifies neither impossibility nor a minimum.

The query reuses bounded graph searches, not a deployment or transport simulation. Limit product expansion **before** building the model (32 components, 256 states, 4,096 moves). A proof exceeding 128 state entries returns unknown rather than a truncated explanation.

### Choose before the cases are distinguishable

Three attacks have the same caption. Their safe moves are left/right, left/jump and right/jump. Every pair shares a move, but no move works for all three. Revealing just whether the third attack is coming suffices: left works for both other attacks.

Use [`common_actions::common`](../crates/lintpile-core/src/common_actions.rs) only when the project promises a guaranteed response at one decision point. Skip intentional chance. Supply the exhaustive action set and one row per feasible case, with exact allowed actions, source evidence and the full history available before commitment. Include earlier tells, other channels and permitted waiting. If a release requires a single order across all targets, use one history even if the target is known.

- `Covered` gives every shared option for that history. Require complete case coverage before claiming success.
- `Missing(NoMove)` identifies a case with no action even with perfect information. For `Missing(Incompatible)`, cite the returned exclusions. Removing any distinct retained row restores at least one choice within that explanation. A smaller explanation might exist elsewhere.
- Do not equate missing observations with identical histories. Omit uncertain rows and mark the inventory partial. A witnessed conflict survives, but apparent success becomes `Unknown`. An incomplete action universe can invalidate even a conflict: pass `None`. No report is not success.

Run `mise exec -- cargo run --locked -p lintpile-core --example common_actions`. The [examples](../crates/lintpile-core/examples/common_actions.rs) compare a signal at and just after a declared cutoff, then derive permissible installation orders by checking each prefix. The timing numbers are fixture inputs, not human performance estimates. Reactions to later observations require a different model.

### Assign exclusive positions

Three units may each have a legal spawn hex but share just two choices. Conversely, if the first unit fits A or B and the second fits only A, picking A first can falsely suggest a shortage. Use [`lintpile_resolution::assignment::assign`](../crates/lintpile-resolution/src/assignment.rs) for bounded groups that must fit **simultaneously**, one slot per demand and at most one demand per slot.

1. Supply a `Pool` for each side, keyed by stable occurrence ID with original locations. Two identical ingredients in different grid positions count twice. Two references to the same hex count once. Resolve inconsistent declarations before constructing the maps. Mark missing members on the affected side with `Inventory::Partial`.
2. Return `Some(Fit::Confirmed(evidence))` for a legal pair, `Some(Fit::Possible(evidence))` for an independent unresolved pair and `None` only for a known exclusion. The operation checks every pair once in key order. Run separate queries for different profiles; do not pool mutually exclusive choices.
3. `Assigned` supplies a complete confirmed pairing. `Shortage` gives the demand sites and **all** their possible neighbors, including those reachable only by rearranging other assignments. Report the counts and related sites, not a claim that one particular item is impossible. `Conditional` shows a possible assignment and which of its edges need confirmation. It does not prove those edges are necessary in every solution. Treat it and `Incomplete` as unknown, not violations.

A known shortage survives extra demands but might be repaired by unlisted slots. A confirmed assignment survives extra slots but might fail with unlisted demands. These guarantees require additive inventories. Do not use this operation for stacked capacity, bundles, shared attachments, or constraints between pairings.

Run `mise exec -- cargo run --locked -p lintpile-resolution --example exclusive`. The [examples](../crates/lintpile-resolution/examples/exclusive.rs) model the group-only remainder of [Luanti shapeless crafting](https://github.com/luanti-org/luanti/blob/81b84b8e8a5e17c09e56dbb14dd3090b2a87f2ba/src/craftdef.cpp#L599-L674) and a simultaneous wave with [one unit per occupied map location](https://github.com/wesnoth/wesnoth/blob/7eb44091379031615cd58fc6e4de2da1cf3c4748/src/units/map.cpp#L193-L204). The wave policy supplies legal zones; the examples are not engine parsers or simulations.

### Check records in one scope

A French mono track and an English stereo track do not provide French stereo. Use [`records::inspect`](../crates/lintpile-core/src/records.rs) with `(scope, id, row)` triples. Put the release, target or effective profile in the scope. Test all required properties **on one row** inside the callback. Return `Covered` with a witness, `Missing` with contrary evidence or `Unknown` for undecided rows. Repeated IDs within the scope are ambiguous, not two matches. The result keeps the evidence in ID order.

- `any()` requires at least one match. A verified empty scope fails.
- `all()` permits an empty scope. Use it for an if-present policy, not to prove presence.
- `exactly_one()` counts matches. For a unique occurrence that must pass, check uniqueness **before** testing success. Otherwise one pass and one failure could look like a unique occurrence.

`Inventory::Partial` permits omitted distinct rows. A known match still proves existence, a counterexample refutes universality and two matches refute uniqueness. Otherwise expect `Unknown` when missing evidence could change the answer. If an omitted record could invalidate an existing identity, do not supply that identity as confirmed. Pass final undecided results to `RuleContext::matched` or call `out.incomplete()` when handling the outcomes explicitly.

Run `mise exec -- cargo run -p lintpile-core --example scoped_records` for [track and CI step examples](../crates/lintpile-core/examples/scoped_records.rs). The caller supplies normalized records and validates inventory boundaries. This operation checks one scope at a time and retains its witnesses. For already unique cases where only the first examples matter, use `coverage::compare` below.

### Grounded derivations

A recipe needs both the compiler and source. A graph edge from either input to the output would let source alone prove the shader is buildable. Use [`grounded::derive`](../crates/lintpile-core/src/grounded.rs) when several facts must hold together. For ordinary paths with a single prerequisite, prefer [conditional paths](architecture-checks.md#target-specific-witnesses-for-native-rules).

1. Fix one snapshot and configuration. Collect `Clause` values from independent contributors under unique, stable occurrence IDs. Include the contributor in the ID if local keys can collide. Validate IDs before inserting into a map. Empty requirements assert a fact; multiple clauses for a fact are alternatives.
2. Derive once, inside a provider if needed. The worklist starts from asserted facts and only enables a clause after **all** its requirements hold. A cycle cannot start itself. Bound the input in the adapter. For omitted evidence or a cutoff, pass `Inventory::Partial` and only confirmed clauses. Rebuild after edits.
3. Iterate `facts()` or ask for `proof(&goal)`. A proof lists source IDs in replay order, not every possible explanation. Preserve `inventory()` separately even on success. Without a proof, expect `Missing(())` for complete input and `Unknown` otherwise.

Run `mise exec -- cargo run --locked -p lintpile-core --example grounded` for [dialogue and build examples](../crates/lintpile-core/examples/grounded.rs). A player can arrive with a key or spend it to open a gate. Neither visit proves they can show a key at the open gate. The adapter derives reachability of whole states, then checks a [finite condition](#finite-conditions) across visits. A later pickup makes the response possible only when a separate manifest confirms the pickup asset is present. The proof includes both the path and the manifest line. Keep every field affecting future choices in the state, including turn or history when relevant. Do not combine mutually exclusive facts, infer negative guards from missing observations or model consumption by deleting facts.

### Finite conditions

Use `records::inspect` with one stable ID per legal row. Compose [conditions](#compose-native-conditions) on that row before asking which rows matched. For example, if the only supported flag pairs are `00` and `11`, both flags can be true, but neither row satisfies `A && !B`. Combining the flags from different rows would invent `10`.

- `matches()` retains all satisfying IDs and evidence in key order. `active()` returns the first witness even if other rows are uncertain. Preserve incomplete coverage separately (`!complete()`), including when reporting a known hit.
- `Missing(())` from `active()` means every legal row was ruled out. Inspect `contrary()` for the blockers. Unlike `any()`, `active()` returns `Unknown` for an empty domain, even a completely enumerated one. An empty menu history cannot prove a guard contradictory.
- Return `Unknown` for unresolved row decisions. An omitted partition or traversal cutoff needs `Inventory::Partial`. Keep distinct paths separate, including different writes on the way to the same menu.

Run `mise exec -- cargo run --locked -p lintpile-core --example finite_conditions`. The [two consumers](../crates/lintpile-core/examples/finite_conditions.rs) take effective flags after file-local overrides and reachable visits after transitions. An earlier selected arm blocks a later `#elif`; another available response does not block a menu choice. Neither adapter parses source, constructs reachable states or decides whether dormant code is a defect.

### Coverage across legal cases

A package can read the right cached value without recording the input that should invalidate it. Another package initialized the cache. Changing worker placement can hide the problem even when clean outputs agree.

Run `mise exec -- cargo run --locked -p lintpile-core --example worker_reads`. The [example rule](../crates/lintpile-core/examples/worker_reads.rs) reports the use in Forest, the first read in Town and a different schedule that tracks Forest. It uses a [typed native rule](#native-rules-over-typed-inputs) over resolved project facts, not C++ source. It does not recommend skipping any work.

1. Fix one snapshot and one requirement, such as a metadata key needed on every worker. Supply the legal, applicable cases under stable, unique IDs. Use [`Coverage`](../crates/lintpile-core/src/coverage.rs) to combine facts **inside each case**: `constructed.and(enabled).or(sender.and(receiver))`. Match the actual input, destination and target first. Neither a sender in another run nor an unknown override proves delivery.
2. For a read observed only on initialization, build one [`Attribution`](../crates/lintpile-core/src/first_use.rs) per schedule. Feed `once` in execution order, including cache warmers. The cache slot identifies who shares a value. The credit key identifies which output records an edge. For example, the [batch indexer](../crates/lintpile-core/tests/first_use.rs) shares a palette per process but credits individual depfiles. Use `record` for direct reads or explicit entries, not a session-wide log.
3. Call `coverage` with `Inventory::Complete` only when all alternative credit routes for that key were inspected. For an uncertain initial cache state or reset, `invalidate` the slot before the next use. For unknown ordering or unbounded alias effects, return `Unknown` for that case. Keep credit keys distinct across revisions or replacement of the output.
4. Call `compare` across the cases. A proven gap can coexist with partial inventory. Preserve both. `all_covered()` requires a nonempty, fully covered domain. Set the case inventory to `Partial` for an enumeration cutoff. Do not pass a truncated history as a complete case.

`compare` visits the supplied cases once per requirement and keeps only the first witness of each kind in key order. It does not generate permutations. Each attribution retains one entry per slot and one per credit key, not the whole event stream. Prefer [protocol rules](#ordered-events-per-identity) for transitions on a single identity.

### Bind C# property contracts

`m.vertices[i] = next` reads a property. Whether the write reaches the mesh depends on *which* property and *which* API version. Adding `using Mesh = Studio.Mesh;` can change the answer without changing the method. Never use a list of known effects as a list of visible types.

1. Build one [`csharp_api::Surface`](../crates/lintpile-syntax/src/csharp_api.rs) per compilation. Supply the exact API and version, visible type identities (assembly and qualified name) with declaration sites, and a `Catalog` of reviewed getter and setter facts. Include every competing type even if it has no fact. A version range for enabling a rule isn't evidence for a particular build.
2. Call `surface.bind(path, &root)` once per file. Pass an original `member_access_expression` to `file.resolve`. A hit carries the parameter and use nodes, import if any, declaration, target, property, accessor role and supporting fact. Keep gaps as partial coverage. Rebuild on snapshot, target or reference changes.
3. Apply policy. The [example](../crates/lintpile-syntax/examples/csharp_api.rs) supplies [array writeback](#trace-c-array-stores) with copy and element behavior. A separate policy reviews potentially instantiating reads. `r.material = m` uses the setter, `r.material.color = c` uses the getter, and `(r.material = m).color = c` uses the setter. None proves the statement ran.

For a build manifest, use [`VisibleTypes::collect`](../crates/lintpile-syntax/src/csharp_api/compilation.rs) and then `surface(&catalog)`. Supply the same consuming assembly, target and build revision on the active source list and the visible reference summary. The producer must pin those to the proposed workspace bytes, options and reference identities. Rebuild after any change. The helper checks matching keys, not the truth of an export. Use `Inventory::Partial` if generated sources, reference visibility or other inputs are uncertain. Do not infer membership from discovered `.cs` files.

Active files require complete bounded reads. A missing file is not a removal. The helper indexes ordinary non-generic classes, structs, interfaces and enums with plain names (namespace prefixes under 1,024 bytes). It refuses unsupported shapes such as partial or file-local types and conditional declarations. A source definition hides references with the same qualified name, even without a contract. Two references still compete in its absence. See the [snapshot and precedence controls](../crates/lintpile-syntax/tests/csharp_compilation.rs).

Run `mise exec -- cargo run --locked -p lintpile-syntax --example csharp_api`. Its closed fixture uses the Unity 6000.1 reference built from `6000.1.17f1`: [vertices](https://docs.unity3d.com/6000.1/Documentation/ScriptReference/Mesh-vertices.html) and [sharedMaterials](https://docs.unity3d.com/6000.1/Documentation/ScriptReference/Renderer-sharedMaterials.html) return copies, while [material](https://docs.unity3d.com/6000.1/Documentation/ScriptReference/Renderer-material.html) can instantiate a material. The fixture assumes unique pinned assemblies and setter copy-in. Verify those separately before using them in a project.

This is not a compiler or SDK inventory. Require valid source with ordinary instance properties, no implicit or global imports, hidden dispatch or nested types. Use file-level namespace imports and type aliases, one global non-partial class with no base list, non-generic block methods and plain named by-value parameters. The [controls](../crates/lintpile-syntax/tests/csharp_api.rs) exercise conflicting types, `global::` qualification, stale targets and unsupported contexts such as `nameof`, lambdas and compound assignments. Accesses must reach the method within 64 ancestors.

### Trace C# array stores

`r.sharedMaterials[i] = next` and `r.sharedMaterials[i].tint = next` both start with a getter. If the getter makes a shallow copy of references, the first store replaces a slot in a discarded array. The second edits the shared item. The field is illustrative, not an engine API claim.

Call [`csharp_slots::analyze`](../crates/lintpile-syntax/src/csharp_slots.rs) on a C# method node. The callback receives the original receiver parameter, member, index, optional field and spans of any whole-array setters. Supply a contract **only** for a verified binding and target:

- `Getter::Snapshot` means each read returns a fresh, unretained shallow copy and each setter copies in at that statement. `Getter::Live` gives a stable writable array without a modeled setter.
- Use `Elements::Inline` for value elements and `Elements::References` for shared items. Verify the actual field effect, independent assignment values, stable index, ordinary array access and normal completion. Unknown symbols, hidden conversions or effects, ref returns and proxy setters require abstention.

The operation builds the [writeback steps](#copies-and-writeback). `store.getter` identifies the particular read even through `var` aliases. `destination` distinguishes the owner, a snapshot and a referenced item. `reaches` answers whether this store survives to the final read of that slot or field. A later setter can overwrite an earlier publication.

Run `mise exec -- cargo run --locked -p lintpile-syntax --example csharp_slots`. Two [project rules](../crates/lintpile-syntax/examples/csharp_slots.rs) share [one provider](#share-typed-analysis-providers). One reports only direct discarded stores, not intentional scratch arrays. The other requests review for shared edits. The [controls](../crates/lintpile-syntax/tests/csharp_slots.rs) include a live lookalike, missing contracts and repeated getters. The example's type table only holds for its closed fixture. No stock name-based rule or automatic writeback.

Start with a straight-line block of at most 4096 syntax nodes, one named by-value receiver, one member, one stable index and one projection. Grouping, simple assignments, an initial increment or decrement, `var` aliases and copy-in from a named local are supported. A rejected method returns `None`, not an empty finding set. Preserve partial coverage when it was required.

### Compare C# operands

Use [`MethodReads::collect`](../crates/lintpile-syntax/src/csharp_reads.rs) once on a C# method in an existing ast-grep tree. Use `argument` on a call or indexer list for a plain written argument. Pass two expression nodes in source order to `compare`. A foreign tree or reversed pair is not a candidate. `Unresolved` means the spellings match but binding evidence is insufficient. Inspect each operand for direct or nested `Pop()` or `Dequeue()` syntax, not proof that it executes.

The supported parameter case gives the written type, declaration and first intervening direct assignment site, not a value or proof of purity. The analysis abstains on locals, getters, ref parameters, captures and unsupported uses. It neither resolves implicit conversions nor proves execution order. Compare receivers independently of keys. A one-lookup rewrite also changes evaluation count.

Run `mise exec -- cargo run --locked -p lintpile-syntax --example repeated_reads` for [three probes](../crates/lintpile-syntax/examples/repeated_reads.rs) over [one recording fixture](../crates/lintpile-syntax/examples/reads.cs.inc). `Reads.Run()` evaluates an assertion stand-in, an ordinary string comparison and a guarded indexer. The last column below counts getter calls across all three. Each row makes the same six operand reads.

| Case | Both comparisons | Index result | Getter calls |
| --- | --- | --- | --- |
| Parameter, shadowing local, literal | true | 11 | 0 |
| Getter or parameter with implicit conversion | false | 22 | 6 |
| Reassigned key | true | 22 | 0 |
| Reassigned receiver | true | 33 | 0 |
| Direct or wrapped dequeue | false | 22 | 0 |

Both existing YAML guards select the same seven of nine cases, excluding the two dequeues. Requiring literal or parameter evidence without a recorded assignment would drop the useful local case from both, filter the getter from both and the two writes from the lookup, yet still admit the conversion. These probes do not change either shipped policy.

### Guarded C++ calls

Run `mise exec -- cargo run --locked -p lintpile-syntax --example guarded_calls`. The [two example checks](../crates/lintpile-syntax/examples/guarded_calls.rs) ask which context rejected a dependency and which writer got the bytes. Both consume the same [source analysis](../crates/lintpile-syntax/src/cpp_receivers.rs). It needs no rule pack, engine or build.

1. Call `lintpile_syntax::cpp_receivers::collect` once on the supplied text, or use `from_root` on an existing C++ ast-grep root to avoid parsing again. Use `site.call.span` and predicate spans with `FileContext::location`. Compare `receiver.binding` for the visible name, `storage` for the receiver object and `parameter` for the chain's origin. Spans are local to one snapshot and file. Different parameters need not designate different objects.
2. Inspect `site.guards` for earlier predicate results required by an enclosing branch or a preceding early return. A result need not hold now. Check the target API, ordinary Boolean semantics, pointer stability and intervening effects separately. A proxy can mutate shared data even through a copy.
3. For `static auto quality = cfg.Read(); out.Write(quality);`, join the initializer to the argument by **declaration**, not spelling. The [credit example](../crates/lintpile-syntax/tests/receivers.rs) uses the local's storage duration to distinguish an automatic read, one shared slot and one slot per thread. Supply the output effect, actual sharing domain, initialization behavior and legal schedules before using [first-use attribution](#coverage-across-legal-cases).

The supported slice is direct statement calls and `auto` initializers in file-scope function definitions, on named parameters or simple `auto` aliases, with zero or one identifier argument. Blocks and simple `if` predicates are bounded to 32 scopes and 32 simultaneous guards. Unsupported constructs such as assignments, loops, lambdas and compound conditions discard that function and mark the inventory partial. Parse recovery withholds the whole file. Even complete syntax evidence cannot establish overload resolution, macro expansion, execution or a missing dependency by itself.

### Bind a qualified C++ call

Two `::reserve(64)` calls can select different bodies in the same program. If only `void reserve(bool);` is visible, 64 becomes `true`. After `void reserve(int);` becomes visible, the same argument stays an integer. Looking for an exact match across all linked definitions gets the first call wrong.

1. Build [`cpp_targets::Target`](../crates/lintpile-syntax/src/cpp_targets.rs) once per target and snapshot. Supply every active translation unit by ID with its own parsed root, including declarations in visibility order. Account for headers and macros first. Use `None` for missing input, not an empty tree. Rebuild if any input or membership changes.
2. Call `resolve` on the original call node in that unit. Use `literal` for simple decimal and Boolean literals or supply established scalar argument types. The result identifies the call, first visible declaration, each argument conversion and unique definition. A missing body never selects a worse overload. [Controls](../crates/lintpile-syntax/tests/cpp_targets.rs) cover visibility, conflicting definitions and candidates that each win on a different argument.
3. Run `mise exec -- cargo run --locked -p lintpile-syntax --example cpp_targets`. The [example](../crates/lintpile-syntax/examples/cpp_targets.rs) checks the conversion at the caller and uses [scope exits](#c-scope-exits) on the selected body to check resource ownership.

This closed subset assumes ordinary external linkage, globally qualified free calls, ASCII names, named namespaces and fixed by-value `bool`, `int`, `float` or `double` parameters. Results may also be `void`. No preprocessing, defaults, reference binding, templates, members or inheritance. Unsupported declarations or parse recovery block indexing. A binding does not prove a call executes, a build succeeds or a conversion preserves the value.

### Bind a C++ member call

`Base` defines `warm(int) const`. `Child` adds `warm(double) const`. For a `Child` lvalue, `x.warm(1)` selects the double overload: the base name is hidden. Add `using Base::warm;` to `Child` and the integer overload wins. A child declaration with the wrong arity also hides the base. Failed overload selection never retries lookup in the parent.

1. Build [`members::Members`](../crates/lintpile-syntax/src/cpp_targets/members.rs) once for a closed set of parsed sources. Supply each global class definition once, not once per inclusion. Include the caller and any separate method bodies. Use `None` for unread input. Rebuild after a source, membership or configuration change.
2. For [guarded calls](#guarded-c-calls) on named objects, use `members.resolve_sites("setup.cpp", classify)`. The caller ID selects the indexed tree. Each site keeps its storage and guard evidence alongside a binding or a lookup gap. Supply the same [argument classifier](#bind-a-qualified-c-call) as for free calls. For other direct calls, pass `resolve` the original node and an independently established static class and lvalue access.
3. Inspect the class path and any `using` sites, selected declaration and body, receiver qualification and argument conversions. Run `mise exec -- cargo run --locked -p lintpile-syntax --example cpp_members`. The [example](../crates/lintpile-syntax/examples/cpp_members.rs) checks whether a size became a Boolean switch and whether a known resize affects only a copy. The copy and its const view share storage but select different bodies. A non-const method alone does not establish a write.

For `const Cache& source`, `auto& alias = source` keeps both storage and const access. `auto copy = source` gets new storage and drops top-level const. `const auto& view = copy` adds const access without undoing the copy. `receiver.qualification` points to the effective `const` token when present. The [qualification controls](../crates/lintpile-syntax/tests/cpp_access.rs) check both overload choice and storage. A mutable receiver can still select a const method. A better receiver conversion but worse argument conversion need not give a unique winner.

Use the automatic route only when simple type names directly denote the indexed classes. No deduction through type aliases, volatile objects or pointers. A partial receiver walk or any failed binding makes the site inventory partial. Keep valid witnesses without inferring that unobserved calls are safe. Guards describe necessary conditions, not additional executed calls.

The [controls](../crates/lintpile-syntax/tests/cpp_members.rs) assume valid input with visibility and preprocessing already accounted for. Use public nonvirtual methods with simple by-value scalar arguments, a single public base chain of at most 32 classes, and `using` from the direct base. No templates, pointers, ref-qualified methods or dynamic dispatch. Unsupported class syntax can block the entire index. A missing base can hide a virtual declaration, so even an apparent local match requires a complete chain.

### C++ scope exits

`Save outer{s}; Reset reset{s}; paint(s); return s.tint;` can return red while leaving the caller's tint blue. `Reset` writes white on destruction, then `Save` restores the caller's blue. Swap the declarations and the same red result leaves the caller white.

Use [`cpp_flow::lower`](../crates/lintpile-syntax/src/cpp_flow.rs) for paths through a resolved, nonthrowing C++ function. Prefer [guarded calls](#guarded-c-calls) if you need only receiver and guard evidence.

1. Pass one parsed top-level definition and `Contracts`. Give repeated immutable choices the same ID and supply their polarity. Distinct choices must vary independently. For each statement supply the whole effect, including [helper writes](#ordered-helper-effects), and for each declaration the ordered actions on destruction. Empty means proven harmless; unknown calls or lifetimes need `None`.
2. Pass `flow.nodes` and `flow.entry` to [exit analysis](#correlated-paths-to-effective-exits). A return captures its scalar before destroying only the objects constructed so far, in reverse order. `flow.decisions(exit)` gives the executed expression spans and truth values, even when two arms have the same successor. A cleanup points back to its declaration with `Site::cleanup` set.
3. Run `mise exec -- cargo run --locked -p lintpile-syntax --example scoped_cleanup`. The [example](../crates/lintpile-syntax/examples/scoped_cleanup.rs) checks caller tint and outstanding targets separately. The [tests](../crates/lintpile-syntax/tests/cpp_flow.rs) cover nested scopes, shadowed saves and release through a copied handle.

This adapter handles ordinary blocks, if/else, declarations, expressions and returns. Supply resolved bindings and side-effect-free conditions and return operands. No implicit exceptions, jump targets, loops, macro expansion or inferred API contracts. Parse recovery, preprocessing directives and exceeded construction bounds (32 scopes, 4096 syntax or output nodes) can reject a function. An opaque operation blocks its path. Keep witnesses on other paths without certifying safety.

## Version requirements

Use `lintpile.requires` to limit a rule to a target, for example `requires: { unreal: ">=5.4, <6" }` under `lintpile`. Every comma-separated comparison must hold. Use `=`, `==`, `!=`, `<`, `<=`, `>` or `>=`. A bare version means equality, not a compatible release range.

Write one to three decimal components with an optional `v` prefix. Missing components count as zero. A `-prerelease` or `+build` suffix may contain dot-separated names made of ASCII letters, digits and hyphens. Comparisons ignore these suffixes. Empty or malformed clauses fail rule loading even if the project has no matching target.

## Ambiguous C and C++ headers

For YAML rules, a `.h` file defaults to C. A `cpp` or `unreal` entry in
`[targets]` selects C++ for these headers, even without C++ syntax.
Otherwise Lintpile looks for C++ syntax such as a class, qualified name,
access specifier, catch clause or Unreal reflection macro. A marker in a
comment or string is not enough. This is a heuristic over source, not
a preprocessor or a compilation database. If headers contain only
shared syntax, set a target when all ambiguous headers in that project
should use C++ rules.

Test the same input under `.h` and an explicit suffix like `.hpp` or `.c`.
Check the actual rule IDs: text checks and clone detection can still run
even when the parser did not select the language your rule needs.

## Defold scripts

Declare `defold` in `[targets]` (for example, `defold = "1"`) to run Lua rules on
`.script`, `.gui_script` and `.render_script` files. This uses the existing Lua
grammar, not a Defold runtime. File filters see the original path: a rule
limited to `**/*.lua` still excludes these files. Without that target, a
`.script` suffix alone does not select Lua. See the [GUI fixture](../crates/lintpile-smells/src/patterns/tests/menu.gui_script)
for a test-local declaration.

## Loading extra rules

Use the default CLI or `lintpile-smells`. For a one-off check or a preview of the active rules, run:

```sh
lintpile check --rule-dir team-rules --rule local.yaml
lintpile rules --no-builtin-rules --rule-dir team-rules --format json
```

For a persistent project policy, put the directories in `lintpile.toml`:

```toml
[linters.yaml]
use_builtins = true
rule_dirs = ["rules", "../shared-rules"]
```

Lintpile loads sources in the following order. Later sources replace earlier rules with the same ID.

1. Embedded YAML packs, unless disabled by `--no-builtin-rules` or `use_builtins = false`. Native checks remain active.
2. Configured `rule_dirs` (default `["rules"]`), relative to the configuration directory. Missing directories are skipped unless marked required.
3. `LINTPILE_RULE_DIRS`, a path list separated by `;` on Windows or `:` on Linux and macOS.
4. Repeated `--rule-dir` directories, in order.
5. Repeated `--rule` files, in order, even when a directory flag appears later.

CLI and environment paths resolve from the working directory. Missing or wrong-type paths supplied this way produce exit code 2. Directories are searched recursively for `.yaml` and `.yml` files. Every rule document needs a nonblank string `id`. Empty documents are skipped. Duplicate IDs within one source are errors.

To require a studio layer and allow just one intentional replacement:

```toml
[linters.yaml]
rule_dirs = ["studio", "project"]
required_rule_dirs = ["studio"]
allowed_overrides = ["studio/probe"]
```

`required_rule_dirs` marks entries in `rule_dirs`; it does not change their order. Each must be a directory that loads at least one rule. Missing, empty or unlisted required packs and unavailable YAML support are configuration errors (exit 2), including on cache hits and in shadow mode. No baseline is written. Git staged checks use the proposed policy and pack files unless you explicitly select an external configuration.

Omit `allowed_overrides` for normal last-source-wins behavior. Set it to `[]` to reject every cross-source YAML ID collision, including identical definitions. An allowed ID can be replaced by any later source. This is not a trust check on that source. Same-source duplicates always fail.

`lintpile explain studio/probe --format json` shows `origins` in load order (last wins) and `effective_severity` after `[rules]` overrides. These describe the loaded policy, not whether a particular file or target activates the rule. Keep inspection output local when paths are private.

### Observe one rule during an embedded check

Use [`Check::observe`](../crates/lintpile/src/lib.rs) instead of `run` for one uncached check. The path is relative to the project root. It does **not** select extra files. Use `paths` or `changes` as usual to set the scope.

```rust
let (report, decision) = lintpile::Check::new(root)
    .observe("a.rs", "smells/rust-dbg-macro")?;
```

For example, `drop(1);` misses the literal trigger. With `let dbg = 1;`, the rule enters the scan but there is no macro to test. Debug performance traces can show indexing, not how many nodes the matcher saw. [These comparisons](../crates/lintpile/tests/observe.rs) also cover a different macro, an inline suppression and an Unreal version requirement.

- `NotScanned` means no selected file pass at that path, not proof of an exclusion. `Unavailable` includes unreadable text, unsupported native rules and unknown IDs.
- `Skipped` identifies a language, rule path or disabled declaration, target requirement or literal prefilter rejection.
- `Evaluated` counts raw matches before binding checks, proposed diagnostics before policy, inline suppressions and diagnostics kept before baseline filtering. A severity override can disable a proposal before suppression. Inspect the returned report for final findings and enforcement. The indexed walk counts matcher calls; the single-rule iterator hides failed attempts, so its call count is `None`, not zero.

Observation does not install a tracing subscriber or record source text. The ordinary report can still include private content. Do not combine observation with `allow_cache`: replayed diagnostics cannot establish which matcher ran.

Use `LINTPILE_CONFIG` to select a config file instead of searching parent directories. An explicit `--config` wins. The selected file's directory becomes the workspace root.

## Structural example

A local TypeScript rule can match a logging call with a variable argument list.

```yaml
id: team/debug-log
language: TypeScript
severity: warning
message: Review this debug log before shipping
rule:
  pattern: console.debug($$$ARGS)
lintpile:
  category: smell
  confidence: medium
  triggers: ["debug"]
  hint:
    message: Remove the log or route it through the project logger.
```

Place the YAML under a configured rule directory. Put a fixture under its tests directory with the directive immediately before the target. Both `test-rules` and `lint-rules` reject an `ok:` assertion if the line after the directive stack is blank or missing. For engine-gated examples, put a standalone directive such as `// lintpile-target: unreal=5.5, unity=2022.3` at the top of the fixture. Target names ignore ASCII case. The last assignment wins, including its spelling. Other project targets stay in effect. This override affects both fixture commands, not ordinary checks.

**Moving older target directives:** keep them in the first 20 lines, before code, prose comments or other content. The leading block may contain blank lines and standalone `ruleid:`, `ok:`, `lintpile-exact:` or `lintpile-target:` comments. Start each directive immediately after `//`, `#`, `--` or a single-line `/* ... */` opener and optional whitespace. A target in an assertion stack is not the example. Do not leave a blank line before the example. Marker text in strings or later comments no longer changes the target.

```ts
// ruleid: team/debug-log
console.debug(value);
// ok: team/debug-log
console.info(value);
```

- Prefer structural constraints such as `kind`, `inside`, `has` and `not`. Use regexes to refine text on a structurally selected node, not to parse a statement. Examples include names, string contents, [Bash option words](../crates/lintpile-smells/src/patterns/bash-smells.yaml) and [C# unary operators](../crates/lintpile-smells/src/patterns/csharp-smells.yaml). Test a similar node that should not match. A prefilter must be necessary for every match. Check spaces, comments and line endings.
- Place built-in `.yaml` or `.yml` documents directly in [smells patterns](../crates/lintpile-smells/src/patterns/) or [Unreal patterns](../crates/lintpile-unreal/src/cpp/patterns/). Cargo embeds them automatically in filename order. Keep fixtures in `tests/`. Later configured directories can override earlier rules. Duplicate IDs within one directory are errors. Malformed Lintpile metadata must fail loading.
- Stack assertions directly above one example. Control errors point to the directive; unexpected or missing hits point to the example. Identical repeated `ok:` or `ruleid:` controls count once per example and use the first directive. Exact span multiplicity still matters.
- `test-rules` and `lint-rules` recognize first-line assertions after one leading UTF-8 BOM. The signature still counts toward file byte offsets and stays in the input for golden comparisons.
- Leave uncertain edits out. Pair a diagnostic with an expected outcome. For `case.py`, use `case.fixed.py` for a real change or `case.unchanged.py` for exact preservation. Use only one companion per input. Move or rename both together: `test-rules` and `lint-rules` reject a companion without its input in the same directory. Only the marker immediately before the extension counts, so `case.fixed.debug.py` is an input. Rename any existing identical `.fixed` companion to `.unchanged`. Both checks run safe fixes in memory and compare exact bytes. Keep the `ruleid:` assertion so a missed diagnostic cannot pass as a withheld edit.
- Run `mise run test-rules`, inspect the registered rule with `mise exec -- cargo run --locked -q -p lintpile-cli -- explain team/debug-log --format json`, then follow the [quality checklist](quality-standards.md).

## Match script calls

For JavaScript, TypeScript, Python or C# (including Unity scripts), match the
callee without spelling out the grammar's call node and field names:

```yaml
id: project/review-play
language: CSharp
severity: hint
message: Review playback on $OWNER
rule:
  matches:
    lintpile-script-call:
      CALLEE: {pattern: $OWNER.Play}
```

`audio.Play(clip)` reports the whole invocation with `audio` captured.
Passing `audio.Play` as a method group doesn't match. Neither does a JavaScript
or TypeScript tagged template. The [matcher](../crates/lintpile-syntax/src/utilities/script-call.yaml.inc)
checks syntax, not receiver type or binding. Keep project-specific exclusions
on the caller, like the [JavaScript logger rule](../crates/lintpile-smells/src/patterns/js-smells.yaml).
The name is reserved in those four grammars even with `use_builtins = false`.

For native Python and JavaScript checks, depend on `lintpile-syntax`, not a rule pack. Borrow the existing ast-grep tree
with [`lintpile_syntax::script`](../crates/lintpile-syntax/src/script.rs).
Use `top_level_calls(&root)` for direct expression statements only. `None`
means unsupported or recovered syntax, not a clean file. To inspect nested
calls, use `ScriptCall::from_node` during your existing walk and handle syntax
errors there. `call.argument(1)` selects the second written expression;
`call.string_argument(1)` distinguishes a plain string from a missing or
nonliteral argument. In `play(*args, 'jump')` the second written argument is
`'jump'`, but its runtime position is unknown. Never infer parameter binding
from this index.

A separate YAML host can enable the `yaml` feature of `lintpile-syntax` and use
[`Utilities::embedded` and `compile`](../crates/lintpile-syntax/src/utilities.rs).
The registry supplies matchers, not a catalog. Register only the rules you want.

## Native packs

### Match text without counting bytes between lines

For a line-oriented rule, start with the complete UTF-8 file. This example
finds the first literal marker on each non-comment line:

```rust
use lintpile_core::{FileContext, Location};

fn markers(ctx: &FileContext) -> Vec<Location> {
    let Some(file) = ctx.source() else { return Vec::new() };
    file.lines()
        .filter(|line| !line.text().trim_start().starts_with('#'))
        .filter_map(|line| line.find("DEBUG_ONLY"))
        .map(|hit| ctx.location(hit.span()))
        .collect()
}
```

Declare the text requirement separately. If a pass already provides the
complete file text, use `SourceSlice::new(text)` instead. The [source view](../crates/lintpile-core/src/source.rs)
borrows the input. Skipping lines preserves the file offsets, including the
bytes in CRLF. `line.get(start..end)` selects a local byte range and returns
`None` for invalid UTF-8 boundaries or bounds. Use `hit.text()` for the
matched spelling and `hit.span()` for its file location.

Use a parser for syntax. For example, the [placeholder rule](../crates/lintpile-smells/src/placeholder.rs)
selects a whole comment by its parser range before matching inside it. Start
from the original source, not decoded strings or normalized copies.

### Project derived text

Use [`Projection`](../crates/lintpile-core/src/projection.rs) when a reader
builds a second UTF-8 text. Supply nonempty `CopySegment`s in derived order.
Record the original file byte range and the destination byte offset **while
copying**. Matching bytes validate a copy but cannot identify which of two
identical snippets the reader selected. Omit transformed bytes.

Analyze `map.text()` and pass its half-open `DerivedRange::Utf8Bytes` to
`map.project(file, range)` with the same `FileContext`. Rebuild on a new
snapshot. Only use `file.location(span)` on success. Two adjacent runs
separated in the source cannot give one exact span, even for an insertion at
their join. Decide separately whether to show a containing location or abstain.
An exact location does not make an edit safe.

The [runnable readers](../crates/lintpile-core/examples/projected.rs) use
selected Markdown lines and one XML attribute. A fixed base misses indentation
on later lines. `roxmltree` gives the raw attribute range, but applying a
decoded offset after `&quot;` to that range selects `quot;` instead of `false`.
Neither reader treats a logical record number as a byte offset.

### Register a pack

Implement [Linter](../crates/lintpile-core/src/rule.rs), declare consistent metadata and use file-relative byte spans. Supply a stable cache key for any additional analysis inputs. In CLI regression tests, use [the registration helper](../crates/lintpile-cli/tests/regression/registration.rs) to check a native JSON diagnostic against the catalog. Assert the expected severity and edit separately: a fixable rule can decline an edit. Exercise workspace rules with the memory filesystem. Inline fixtures run file checks only. Override `Linter::workspace_only` for IDs that can **only** fire during workspace analysis. In a mixed pack, select the individual IDs, not the whole pack. The default preserves existing implementations and does not establish that a check ran. Both fixture commands reject assertions for declared workspace-only rules, even `ok:` examples. Use a workspace test or run `lintpile check` on a project with the required companions instead.

Add the optional standalone feature, register the pack in the [stock factory](../crates/lintpile/src/stock.rs) and workspace policy, and verify the reduced and standalone builds.
