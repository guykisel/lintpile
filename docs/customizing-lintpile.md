# Customize Lintpile

Start with a rule that runs in the standard CLI. The example studio has a Python helper called `cook_assets`. Calling it without a target lets a worker choose the wrong platform. The desired result is one diagnostic on the empty call, with no edits.

For examples that recommend a language idiom or point to a studio helper, see [idioms and reuse](idioms-and-reuse.md).

## Run a private rule

From the repository root, use the sample [configuration](../examples/studio/lintpile.toml), [rule](../examples/studio/studio-rules/cook.yaml) and [fixture](../examples/studio/tests/cook.py). No registration in the built-in CLI is needed.

```powershell
mise exec -- cargo run --locked -q -p lintpile-cli -- --config examples/studio/lintpile.toml explain studio/explicit-cook-target --format json
mise exec -- cargo run --locked -q -p lintpile-cli -- --config examples/studio/lintpile.toml test-rules tests
mise exec -- cargo run --locked -q -p lintpile-cli -- --config examples/studio/lintpile.toml check --no-cache --format json
```

1. **Inspect registration.** Expect a high-confidence correctness error from the YAML pack. Verify the rule ID before relying on CI. The sample lists its rule directory in both `rule_dirs` and `required_rule_dirs`. A missing required directory fails; optional ones can be skipped.
2. **Test matching.** Expect one fixture, three assertions and exit 0. The fixture directives apply to the following line. The explicit target and string literal are negative controls. The fixture directory is relative to the configuration root.
3. **Check enforcement.** Expect one finding at line 3 and exit 1. The sample intentionally scans its failing fixture. A regular check treats the directives as comments. In a real project exclude fixtures from ordinary scans and keep running them explicitly with `test-rules`.

With a full distributed binary, replace the command prefix through the standalone `--` with `lintpile`. To adapt the example, copy the rule and fixture to a private project, change the ID everywhere, and list your directory under `[linters.yaml]` in `rule_dirs`. Keep the existing directories you still want. Configuration arrays replace inherited lists.

**Try a change.** Rename the helper in both files and update the trigger. Add an assertion for a multiline call. If a positive test disappears, remove the trigger temporarily. A trigger is safe only when every valid match contains at least one of its literals. For a narrowly scoped API, add relevant negative cases such as an unrelated module with a similarly named function. This example matches syntax and cannot establish which function a Python name resolves to.

## Choose the extension point

| Goal | Where to start | How to verify |
|---|---|---|
| Adjust enforcement | [Policy and target configuration](../lintpile.toml) and [schema](../schemas/lintpile.config.schema.json) | Check both the finding and process status. A category excluded by policy can leave an error advisory. |
| Add a private YAML rule or override | [Rule authoring](rule-authoring.md) | Inspect the ID, test a hit and a near miss, compare two cached runs with an uncached run after editing the rule. Later directories override earlier IDs. A duplicate inside one directory fails to load. |
| Support an Unreal fork | [Reflection alias example](studio-extensions.md) | Keep stock aliases when adding wrappers. Test one stock and one custom declaration against the pinned fork. |
| Analyze binary content or workspace relationships | [Linter interface](../crates/lintpile-core/src/rule.rs) and [pack assembly](../crates/lintpile/src/stock.rs) | Test through in-memory contexts. Change an input outside the edited file and compare scoped and full results. Use workspace tests for cross-file findings. |
| Integrate private source control | [Provider interface](../crates/lintpile-vcs/src/lib.rs) and [engine execution](../crates/lintpile-engine/src/lib.rs) | A custom host can supply a provider. The stock CLI has fixed choices and special handling for staged Git data. Test byte identity, deletes, moves and unavailable scopes. |
| Customize a report | [Output structures](../crates/lintpile-output/src/lib.rs) | Read JSON, agent JSON or SARIF in a downstream tool. Preserve policy status, test missing spans and avoid including sensitive source excerpts. |

### Project-owned dialogue checks

A game can commit its own YAML rules and point `lintpile.toml` at them:

```toml
[linters.yaml]
rule_dirs = ["rules", "dialogue-rules"]
```

This loads patterns for supported languages. It does not install a parser or join facts across files.

### Reuse Unreal Tick call matching

For example, to review a project-specific flush in a frame callback, supply a callee matcher rather than copying the [built-in loader rule](../crates/lintpile-unreal/src/cpp/patterns/unreal-cpp.yaml). This is an example rule, not a default finding:

```yaml
id: project/tick-flush
language: Cpp
severity: warning
message: Review this flush
rule:
  matches:
    lintpile-unreal-tick-call:
      CALLEE: {regex: '^FlushAsyncLoading$'}
lintpile:
  triggers: [FlushAsyncLoading]
```

The [utility](../crates/lintpile-syntax/src/utilities/unreal-tick-call.yaml.inc) matches the whole call in a `Tick` or `TickComponent` body. `CALLEE` sees an identifier or template function, without the leading `::` of an explicitly global call. It can use a local `matches` utility. Keep target requirements, path filters and triggers on the calling rule. The utility is embedded even with `use_builtins = false`. Its name and the two component names below are reserved in C++ `utils`. Rename any local utility with the same name and update its references.

Test `::FlushAsyncLoading()` against `Other::FlushAsyncLoading()`, a stored lambda and `sizeof(FlushAsyncLoading())`. Only the first should match. This is a syntax check: it doesn't resolve an unqualified name, prove a function overrides an engine method or measure a frame hitch. See the [scope and capture tests](../crates/lintpile-smells/src/utility_tests.rs).

#### Reuse just the scope or just the call

The [two project rules](../examples/cpp-matchers/rules/frame.yaml) use the pieces independently:

- [lintpile-unreal-tick-site](../crates/lintpile-syntax/src/utilities/unreal-tick-site.yaml.inc) filters a node selected by your own pattern. For example, this checks a **member** call without imposing the loader rule's global-call restriction:

  ```yaml
  rule:
    pattern: $CACHE.Rebuild()
    matches: lintpile-unreal-tick-site
  ```

- [lintpile-cpp-direct-call](../crates/lintpile-syntax/src/utilities/cpp-direct-call.yaml.inc) accepts the same `CALLEE` matcher as `lintpile-unreal-tick-call` but imposes **no scope filter**. Use it for a bare or explicitly global call anywhere, including inside a stored lambda. It does not establish that the call runs.

Run the [fixture](../examples/cpp-matchers/tests/frame.cpp) from the repository root:

```sh
lintpile --config examples/cpp-matchers/lintpile.toml test-rules tests
```

Expect `cache.Rebuild()` in Tick but not in the stored lambda or `Initialize`. Both `FlushAsyncLoading()` and `::FlushAsyncLoading()` in `Initialize` qualify; namespace and member calls do not.

### Closed identifier catalogs

Use `[linters.identifiers.NAME]` when your project can enumerate **every** valid ID for a namespace. For example, `actions.json` contains `{"actions":[{"name":"jump_heavy"}]}`, `bindings.toml` sets `action = "jump_haevy"` and `player.py` calls `input.press("jump_heavy")` at module level. Add this to `lintpile.toml`:

```toml
[linters.identifiers.actions]
catalog = { path = "actions.json", records = "actions", field = "name" }
references = [{ path = "bindings.toml", field = "action" }]
calls = [{ path = "player.py", function = "input.press" }]
external_ids = ["mod_jump"]
```

Run `lintpile check --shadow --format json`. Expect one `identifiers/unknown` warning on the binding, with the similar declaration in `actions.json` as a related location. Correct the binding and rerun: both references now resolve. Rename the declaration to `dash` and run `lintpile check actions.json`: both unchanged consumers should warn, even without a similar spelling. The check never rewrites a reference.

For JSON files that start with an array, select it explicitly on either side of the lookup. For example, `actions.json` containing `[{"name":"dash"}]` and `bindings.json` containing `[{"action":"fly"}]` report `fly` in the original binding file without a wrapper or export:

```toml
[linters.identifiers.actions]
catalog = { path = "actions.json", records = { root = "array" }, field = "name" }
references = [{ path = "bindings.json", records = { root = "array" }, field = "action" }]
```

`records = "root"` still selects a literal key named `root`. The root array form requires strict JSON (no comments or trailing commas), not TOML. Catalog fields must always be present strings.

For JSON or TOML **references**, use `optional = true` to allow an absent field and `shape = "list"` to check each string in an array. These settings are independent. For example, with `skills.json` containing `[{"name":"dash"}]` and `units.json` containing `[{}, {"skill":"dash","bonuses":["fly","fly"]}]`, both `fly` tokens are reported:

```toml
[linters.identifiers.skills]
catalog = { path = "skills.json", records = { root = "array" }, field = "name" }
references = [
  { path = "units.json", records = { root = "array" }, field = "skill", optional = true },
  { path = "units.json", records = { root = "array" }, field = "bonuses", shape = "list", optional = true },
]
```

An empty list has no references. A missing file or records collection, a present `null`, a wrong shape or a non-string element makes the whole affected selector incomplete. Other fields are checked independently. A field absent from every row is silent when optional, so verify the spelling against a populated example.

To check one level of nested JSON records, select a `children` array in each parent. For example, `tech.json` contains `[{"techs":[{"name":"sailing"}]}]` and `teams.json` contains `{"teams":[{"units":[{"requires":"mining"}]}]}`. This reports `mining` in `teams.json`:

```toml
[linters.identifiers.tech]
catalog = { path = "tech.json", records = { children = "techs" }, field = "name" }
references = [{ path = "teams.json", records = { parents = "teams", children = "units" }, field = "requires" }]
```

Omit `parents` when the JSON document itself is the parent array. Both keys are literal. Every parent must contain the specified array, even for an optional reference field. Empty arrays are valid. A malformed parent or missing child array invalidates the whole selector. All parents share one catalog: IDs must be unique across parents.

- **Inventory:** One authoritative catalog per namespace, plus exact `external_ids` for known aliases or extensions. Use a separate configuration for each active profile. A generated catalog must already be present, current and complete. Do not opt in for open or runtime-defined inventories: Lintpile cannot detect a stale but well-formed catalog. A valid empty JSON array declares no IDs.
- **Data:** Use literal project-relative paths with `/`. Select a top-level string field or set `records` to a top-level JSON array of objects or TOML array of tables (`[[messages]]`). By default each record must contain a single string (`shape = "scalar"` for references). Names are literal, not dotted queries. Data strings are decoded and compared case-sensitively without normalization. Spans include the quotes.
- **Calls:** Only direct `.py` or `.js` expression statements at module level with a plain single- or double-quoted first argument. Parentheses around a whole call, such as `(flags.get("harbor_repaired"))`, still count as a direct statement. Both catalog and state-key checks accept grouping around the literal: `flags.get(("harbor_repaired"))` passes the same key as `flags.get("harbor_repaired")`. A tuple or comma expression is not a plain key. Use ASCII identifiers for the namespace and exact function path. Nested calls, runtime expressions and strings with escapes or embedded quotes are skipped. This matches syntax, not bindings: use only where the configured name always denotes the same API. No scripts run.
- **Evidence:** The spelling budget does not limit exact catalog membership. For suggestions, Lintpile tries letter edits on ASCII spellings of 8–64 bytes from either side. Deleting one interior letter can match a seven-byte spelling in the other set. Ties omit the hint. In contrast, [state keys](#cross-file-state-keys) must qualify on both sides.
- **Coverage:** Without a hint the related path identifies the catalog. Missing, excluded, malformed, oversized or ambiguous catalog inputs (including duplicate or empty IDs) yield `identifiers/incomplete` instead of unknowns when a dependent is selected. An unavailable or malformed script produces one warning per namespace, even if several configured functions use it. Invalid consumer data prevents checking that selector, not other sources. A quiet run does not guarantee full coverage.
- **Scope:** Use the default CLI or `lintpile-smells` with YAML enabled. At least one reference or call selector is required. Scoped checks load allowed context, including unchanged staged inputs, and keep findings touching the selection. Use `[rules]`, not inline comments, to configure severity. Set both `identifiers/unknown` and `identifiers/incomplete` to `"off"` to skip identifier analysis. Configuration is still validated. Either enabled rule needs the inventory, and other checks can still require the same files.

For a different domain, use a second namespace. See the [localization test](../crates/lintpile-cli/tests/regression/identifiers.rs) for TOML definitions, JSON references and JavaScript calls.

### Cross-file state keys

If your project reads and writes the same state through named functions, configure those calls directly in `lintpile.toml`. For example, `quest.py` calls `set_flag("harbor_repaired", True)` but `dialogue.js` tests `has_flag("harbour_repaired")`.

```toml
[linters.state_keys.quest]
sources = ["quest.py", "dialogue.js"]
writers = ["set_flag", "clear_flag"]
readers = ["has_flag"]
external_keys = ["imported_save"]
```

Run `lintpile check --shadow --format json`. Expect one `state-keys/possible-typo` warning on the read with a related location at the write. Correct the spelling or add an exact writer and rerun: the warning should disappear. Use `external_keys` only for real outside providers, such as save migrations. Add another table (for example `linters.state_keys.badges`) for an independent namespace. No project code runs. Both the standard CLI and `lintpile-smells` support this with the YAML pack enabled.

The stock Rust library, umbrella CLI and `lintpile-smells` reject configured `linters.state_keys` or `linters.identifiers` inventories if the YAML pack is disabled or absent from the build. Enable the pack to check those inventories. Empty tables do not require it.

For methods, name the entire receiver path in the same table. For example, to check calls to `save.flags.get("harbour_repaired")` against `save.flags.set("harbor_repaired", true)`, replace the two lists:

```toml
readers = ["save.flags.get"]
writers = ["save.flags.set"]
```

`get`, `other.flags.get` and `player.save.flags.get` do not match. Use separate namespaces for independent stores. The check compares parsed names, not object identity: `self.flags` in two classes has the same spelling.

- **Contract:** Give the complete set of project-relative `.py` and `.js` paths using `/`, not globs. Use ASCII identifiers for namespaces and function paths (`$` is also accepted in JavaScript names). Only the first positional argument of a direct call counts. Aliases, indexed access and calls returning receivers are not resolved. Shadowing does not change selection. When a Python reader starts with a known parameter or comprehension variable, the warning also links its declaration. Check what was passed in: a local name can still refer to the real store. Do not rely on this check if those can supply keys.
- **API spelling:** Both state keys and catalog calls compare each path segment using Python identifier normalization (NFKC) or JavaScript Unicode escapes. Python `flags.ſet` and JavaScript `flags.\u0073et` match `flags.set`. JavaScript `flags.ſet` is a different method. This does not decode escapes in key strings.
- **Evidence:** Keys are case-sensitive plain quoted strings of 8–64 ASCII letters, digits, spaces or `_:-.`. The rule suggests one unique written spelling differing by an interior letter insertion/deletion or adjacent letter swap. Each warning links the first write of that spelling in each file, so selecting any of those files includes the affected read. Repeated writes in one file do not add more links. The check never renames keys or proves a branch unreachable.
- **Scope:** A VCS change to a declared source checks the entire state-key namespace. Removing the only exact write can expose a typo on an unchanged read. This can also show pre-existing warnings in that namespace. Explicit file paths still filter by read and suggested writer locations; use `--changed`, `--staged` or `--since` to review provider edits.
- **Abstentions:** A missing, excluded, unreadable, oversized or malformed source, or a configured writer with a computed or escaped key, prevents a finding for that namespace. A computed read is ignored. A quiet scan does not prove that every key resolves. See [paired tests](../crates/lintpile-cli/tests/regression/state_keys.rs).

### Custom grammars and branch semantics

If your dialogue tools can export facts, try the [stock CLI example](../examples/dialogue/README.md).
It joins state reads with writes and compares sibling guards using a local YAML rule.
The CLI reads the supplied facts, not the original game grammar. For diagnostics
on the original bytes or checks that need a live parser, use a
[downstream native pack](#private-native-pack-or-upstream-contribution).

Projects using the former `[linters.endless_sky]` preview must remove that table (the stock CLI rejects unknown linter settings), its `endless-sky` target and obsolete rule overrides. To retain the checks, adapt the [parser and rules](https://github.com/guykisel/lintpile/tree/617a0ac1fc596adc2f9f7a22159fa1b9a816dc3f/crates/lintpile-smells/src) and [paired tests](https://github.com/guykisel/lintpile/blob/617a0ac1fc596adc2f9f7a22159fa1b9a816dc3f/crates/lintpile-cli/tests/regression/endless_sky.rs) in your host. Read the source inventory, condition prefixes and external keys from your own settings rather than adding fields to Lintpile’s shared schema.

### Example of downstream presentation

This PowerShell example writes a short list for an editor integration. It captures the status before formatting, so a successful formatter cannot hide a failing check. Run it in a script when forwarding the exit status.

```powershell
$raw = mise exec -- cargo run --locked -q -p lintpile-cli -- --config examples/studio/lintpile.toml check --no-cache --format json
$status = $LASTEXITCODE
if ($status -in 0, 1) {
    $report = ($raw -join "`n") | ConvertFrom-Json -ErrorAction Stop
    foreach ($finding in $report.diagnostics) {
        Write-Output ("{0} [{1}] {2}" -f $finding.location.path, $finding.rule_id, $finding.message)
    }
}
exit $status
```

### Private native pack or upstream contribution

The [studio host](../examples/studio/host/src/main.rs) registers the configured
YAML pack and a [native Ember pack](../examples/studio/host/src/ember.rs)
with `run_app`. It does not register the stock files, architecture or Unreal
packs. Use the stock CLI if all you need is the YAML overlay.

Run the [downstream test](../scripts/test_studio.py) from a pinned checkout
with the locked dependencies already available locally (for example, after
`mise run verify`):

```sh
mise exec -- python -B -m unittest scripts.test_studio
```

The test copies the host into a separate Cargo workspace, points its path
dependencies at this checkout and seeds resolution from the workspace lock.
It rejects extra dependencies or version, source and checksum drift before
building with `--frozen`. Cargo stays offline. For a private build, copy the
[manifest](../examples/studio/host/Cargo.toml) and source, adjust the paths
to a fixed Lintpile revision and commit your own lock. A package version
alone does not pin a source revision. See [distribution limitations](vendoring-and-distribution.md).

The invented Ember 2 engine stores one case-sensitive map ID per
`.startmap` file. The host reads the trusted [inventory](../examples/studio/ember.toml)
beside `lintpile.toml` at startup. Only listed retired IDs are errors:
`Harbor` fails, `HarborEast` stays quiet. Silence does not prove a map exists.
The host checks the exact `targets.ember` value and inventory schema, not
just the version advertised in rule metadata. The inventory is working-tree
policy, not staged input. Its contents participate in the pack cache key;
file checks read only the supplied context.

#### Check inherited ability requirements

From `examples/studio/`, use the downstream binary built above:

```sh
../../target/debug/studio-check check --shadow --format json tests/aerial.ability.toml
```

The [aerial dash](../examples/studio/tests/aerial.ability.toml) needs `airborne = true`.
Its parent in [arena mode](../examples/studio/ember.toml) requires `grounded = true`.
Both flags occur, but never together. Expect `ember/impossible-activation` on `any`,
with links to the parent and the mode states. Change only the parent to
`{ grounded = false }` in a copy and rerun the same file: the airborne state now
satisfies both. Rerun all abilities after inventory changes. Cache invalidation
does not select unchanged children.

The [Ember rule](../examples/studio/host/src/ability.rs) checks one variant per
`*.ability.toml`. It uses [finite conditions](rule-authoring.md#finite-conditions),
not tag spelling or an assumed relationship between flags.

- Choose one `mode` and its `revision` (unsigned 32-bit integer). In that mode,
  name one resolved `parent`. Each entry of `any` is a conjunction of Boolean
  requirements; `{}` always matches. At least one alternative must match.
  `policy = "extend"` also requires the parent on **that same row**. `"replace"`
  drops its requirements, not the need for a valid parent reference.
- Export 1–256 complete legal states with identical flag names (up to 32),
  not independent lists of possible values. Mark `complete = true` only when
  the export covers the selected mode. Keep revisions synchronized with the
  source; a matching revision cannot detect a stale export mislabeled as current.
- Use 1–16 alternatives and at most 64 KiB per variant. Use UTF-8 without BOM
  and nonblank names of at most 64 bytes without control characters. An unknown
  flag, missing parent, incomplete mode or revision mismatch yields
  `ember/invalid-ability`, not proof of impossibility. Malformed inventory
  prevents host startup. A matching row does not prove runtime reachability.

#### Check reachable dialogue choices

From `examples/studio/`, run the downstream binary built above (use `studio-check.exe` on Windows):

```sh
../../target/debug/studio-check check --shadow --format json tests/gate.dialogue.toml
```

In the [gate conversation](../examples/studio/tests/gate.dialogue.toml), one route gives the player a badge and another gives a coin. The ordered checks at the café cover every arrival between them. Expect `ember/unreachable-choice` on the fallback, links to both earlier branches and one path into the café. Set `guest = true` in a copy of [ember.toml](../examples/studio/ember.toml) beside the copied project configuration to admit a third route with neither item. Or change `first` to `menu`: the fallback is independently selectable. Neither control should warn. Rerun all conversations after inventory changes; changing a cache key does not select files.

The [native rule](../examples/studio/host/src/dialogue.rs) reads each `*.dialogue.toml` as a self-contained Ember 2 conversation. Unlike a local YAML match, it combines a build feature from `ember.toml` with [reachable states](rule-authoring.md#grounded-derivations) and checks [branch selection](rule-authoring.md#finite-conditions) across those states. This is a project convention, not a general dialogue parser.

- Supply `entry`, all Boolean `initial` flags and `complete = true` only for a closed model. Do not assert completeness for external events, old saves, unknown scripts or unmodeled state.
- A node has `mode = "menu"` (independent) or `"first"` (first match wins), and `choices` in source order. Use `choices = []` to stop. Each choice has a destination `to`. All `when` flags must match before applying the `set` assignments. Omitted tables are empty. An optional `feature` must be declared in `[ember.features]`; false disables the choice without blocking later ones.
- Only enabled choices in visited nodes are checked. A diagnostic distinguishes a false guard from an earlier selection. Related arrival evidence is one example, capped at 16 steps, not proof by itself. There are no automatic edits.
- Use UTF-8 without BOM, at most 64 KiB, 6 flags, 64 nodes and 128 choices. Node, feature and flag names must be nonempty, at most 64 bytes and free of control characters. Invalid, incomplete or over-budget text yields `ember/invalid-dialogue` instead of a reachability verdict. Check source coverage separately for files skipped before parsing.

To rehearse promotion, the test loads Python rules locally with built-ins
off, removes that copy and enables the same embedded rules. It compares
full diagnostics with the private cook rule still active. Only the Python
inputs are compared with the stock CLI; it cannot run the linked Ember pack.

For an upstream YAML addition, put `.yaml` or `.yml` files directly in the [smells](../crates/lintpile-smells/src/patterns/) or [Unreal](../crates/lintpile-unreal/src/cpp/patterns/) pattern directory for automatic embedding. Verify the rule with the binary outside the checkout so a local override cannot mask a missing built-in. For upstream native packs, follow the [layer boundaries](architecture.md) and [quality gates](quality-standards.md). Share only fixtures you can redistribute. A private pack can stay entirely downstream.

See [extension options](extending-lintpile.md) for a checklist covering integration choices and validation.
