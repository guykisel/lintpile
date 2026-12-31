# Linting the rules themselves

Run `mise run lint-rules` on this repository. For a private pack, load the project configuration as usual and point the command at the fixture directory. The default directory is `rules`. Selecting a directory changes the examples, while the configured rule directories and built-ins determine the registry.

```sh
lintpile lint-rules
lintpile lint-rules tests --format json
```

The audit runs locally in memory and leaves source, definitions and golden files unchanged. CI runs it separately from ordinary source checks.

| Exit | Meaning |
|---|---|
| 0 | Fixtures passed. Review any advisory findings |
| 1 | Failed assertion, unknown ID, dangling directive, conflicting registered IDs or empty fixture suite |
| 2 | Setup or execution failed. Check stderr for loader errors, invalid paths or convergence failures |

If a downstream reader such as `head` closes the pipe early, `lint-rules`, `rules`, `explain` and `test-rules` keep their exit status, including a failed fixture result. Other output errors return 2. Read the full stream before parsing JSON.

Rule IDs must be unique across the final set of loaded packs, including
native and YAML checks with the same linter name. Permitted replacements
between YAML layers resolve before this check. Disabling an ID in `[rules]`
does not remove its registration. Give a project rule a distinct ID and
update its fixtures and overrides together.

On a registration collision `lint-rules` reports the first
`rule-audit/duplicate-id` and exits 1 without running fixtures or assigning
coverage. Other commands that load the conflicting rules, including
`test-rules`, exit 2 even without `--strict-rule-ids`.

The JSON report uses `lintpile.rule-audit.v1`. Look up each finding's `rule_id` in `rules` to see the definition origins in load order, with the effective origin last. A differing override prompts review. Identical bundled and local copies are expected. Native IDs participate in fixture validation. Coverage counts and predicate inspection apply to YAML definitions.

Positive counts require an observed match on the annotated line. Negative counts require a quiet result with language, path, severity and target gates open. A negative alone cannot prove the matcher ran through a literal trigger. Use isolated positives as well.

A passing `.fixed` companion counts for a rule only when an annotated positive proposes a safe, valid edit group that changes the input bytes. For example, if one rule removes a log call and another normalizes `warn(7)` to `warn(0)`, starting with `warn(0)` earns transformation credit only for the log removal. Use `warn(7)` to test both. The audit compares each proposal with the original bytes. It cannot tell which edit won a conflict. An `.unchanged` companion checks preservation and earns no transformation credit. Test unsafe edits separately.

### Check template inputs on each match

If `show($FIELD)` and `legacy($OTHER)` share the fix `read($FIELD)`, only the first alternative supplies the operand. A passing golden for `show(hp)` cannot protect `legacy(hp)` from becoming `read()`. Bind the same input in each alternative or split the rule. A single capture and a variadic capture with the same name are different inputs. A bound empty argument list is valid.

- `rule-audit/missing-capture` identifies the fixture, half-open byte range, template role and missing binding, not the captured text. The audit follows transform sources even when a later transform produces nonempty text.
- `rule-audit/unverified-capture` means the binding evidence is unavailable. For example, a nested `rewrite` does not expose its individual child matches. Review those edits even if the output looks right.

Either gap in a fix makes the whole group review-only. Default writes and SARIF fixes exclude it. A gap confined to a message does not veto an independent fix.

### Inspect a fixture execution

Run `lintpile test-rules tests --format json` for `lintpile.rule-tests.v1`. The default stays human-readable. Exit 0 means the fixtures passed, 1 means a fixture failed, and 2 means the run failed (do not interpret missing JSON as a clean suite).

- Look up the pack-relative `fixture` in `fixtures`. The `expected.ruleid` and `expected.ok` maps associate one-based target lines with rule IDs. A valid exact directive also supplies a positive line expectation. `verified_exact` lists IDs whose whole-fixture span comparison passed.
- In `observed.lines`, each line maps matching IDs to `match` or `safe-edit`. The latter means at least one safe proposal would change bytes, not that it won or was applied. For primary spans, `observed.spans` maps each ID to lines and sorted half-open UTF-8 byte ranges from the start of the fixture, preserving duplicates. Locations without a span still count for line presence. A location without a line uses line 1.
- Check `failures` separately. An `ok` that fired has `mismatch: {"kind":"unexpected-hit","rule_id":"test/demo"}`. A missing positive has kind `missing-hit` with the requested `rule_id` and the list of IDs `found` on that line. The same optional `mismatch` appears on audit fixture errors. Check the fixture and line too. Unknown negative IDs, dangling negatives and other errors are not evidence that an `ok` fired.

The engine observes the original file once per fixture and effective target configuration. Assertions, coverage and exclusion baselines use that evidence. Masked prefilter checks, golden edits and alternate matchers still run independently. An absent hit does not prove a rule was active: keep an independent production-path positive.

### Challenge a condition in the audit itself

Changing `&&` to `||` can fail a test even when dropping just one requirement goes unnoticed. Preview a narrower mutation without editing the checkout:

```sh
mise exec -- ast-grep run --lang rust -p 'golden && safe_edit' -r 'golden' --json=compact crates/lintpile-engine/src/rule_tests/audit.rs
```

In a disposable copy, apply only that replacement and run `mise exec -- cargo test --locked -p lintpile-cli --test regression golden_credit_requires`. The mixed fixture should fail: a neighboring fix still changes the file, but the audit now gives an unchanged proposal credit too. Restore the condition and require the same test to pass.

### Challenge exclusions

Run `lintpile lint-rules --exclusions` to ask which inline assertions would catch a missing guard. For this repository:

```sh
lintpile lint-rules --exclusions crates/lintpile-smells/src/patterns crates/lintpile-unreal/src/cpp/patterns crates/lintpile-cli/rules
```

After a passing fixture audit, the command recompiles up to 16 independent deletions per eligible effective YAML rule. It visits `rule`, local `utils` and `constraints`, following `all`, `any`, `not` and the relations `has`, `inside`, `precedes` and `follows`. It removes a `not` predicate (the whole arm for a standalone negation) or one list arm beneath a negation. Indices start at one. It does not expand references, shared utilities or `stopBy` predicates. Check origins and inactive controls first: shadowed definitions and rules without eligible fixtures are not tested.

| Code under `rule-audit/` | Evidence |
| --- | --- |
| `exclusion-protected` | The named assertion would fail. An extra hit can break `ok`; a lost last hit can break `ruleid`. |
| `exclusion-unasserted` | Primary spans changed but no inline assertion caught it. Separate same-line calls or use `lintpile-exact` to check spans and multiplicity. |
| `exclusion-witness` | No primary span changed. Try a closer lookalike and check literal triggers. This does not prove redundancy. |
| `exclusion-invalid` | The deletion did not compile, for example because it left an empty matcher. |
| `exclusion-budget` | More candidates remain beyond the limit. |

The summary keeps one example per changed deletion, preferring a failing assertion. Add `--format json` to see every failing control in each `exclusion-protected` finding. Group by `rule_id` and `protection.predicate` (the deleted YAML path). Each entry in `protection.assertions` names a `fixture` and `kind`. For `ok` and `ruleid`, `line` is the target line. A `lintpile-exact` entry covers the entire fixture for that ID and appears once even when several lines change. The fixture path identifies the input including its target directives.

A single entry means only that assertion caught this deletion in this run. Two entries need not be interchangeable: a function and a lambda can both catch a deleted scope guard but respond differently to a narrower guard. Compare only under the same rule definitions and targets.

The audit compares sorted primary byte spans on the original fixture text with normal gates and triggers, not messages, fixes, golden output or prefilter equivalence of variants. These advisories do not change exit status. Ordinary checks and the default audit do not run these probes.

### Reading branch warnings

For each valid deletion, check whether a passing `ruleid` assertion would lose its last match for that rule on the target line in that fixture. One such assertion protects the alternative. A passing whole-fixture `lintpile-exact` also protects it when deletion changes the primary span multiset for that fixture and rule. A message-only change does not qualify. Otherwise the audit gives one of these advisories.

| Code under `rule-audit/` | What changed after deletion | Next step |
| --- | --- | --- |
| `branch-unasserted` | A matching line went quiet without breaking a positive assertion. | Review the reported example and label it if the match is intended. |
| `branch-detail` | Diagnostics changed but every matching line still has a hit. | Put calls on separate lines or check the exact diagnostics in a regression test. |
| `branch-witness` | Diagnostics stayed identical. | Try a distinguishing example and check for overlapping alternatives. |

For example, if `first(); second()` matches two alternatives of one rule, a single `ruleid` above the line still passes after either call loses its match. Splitting the calls and labeling each one makes both losses observable. So does keeping the single line and asserting both spans with `# lintpile-exact: test/demo 0..7 9..17` in a Python fixture for `test/demo`. These warnings leave the exit status unchanged.

The audit checks direct duplicate predicates and exact predicate/negation pairs inside `all` and `any`. A complement can indicate a contradiction or universal condition. Review captures and enclosing constraints before changing the rule.

For a top-level `any` with two to sixteen alternatives, the audit recompiles the rule without each alternative and compares full diagnostics across eligible fixtures with triggers bypassed. Branch numbers start at one. A surviving removal means the current inputs did not distinguish the branch. An unannotated match can also distinguish a branch, so retain explicit assertions. Larger groups and variants that fail compilation receive separate warnings.

The first run found nine surviving removals across six rules. Eight needed examples, including the Unreal static loader inside Tick. The TypeScript literal `expect(true).toBe(true)` matched the repeated-expression alternative too. A dedicated fixture now protects the literal after removing the narrower alternative.

See the [rule portfolio review](rule-portfolio.md) for measured counterexamples, complexity tests, overlap with existing tools and criteria for retiring rules.

### Does an assertion protect the branch?

At `3627528` on Windows, the second alternative of [`smells/ts-tautological-assert`](../crates/lintpile-smells/src/patterns/ts-smells.yaml) matched `expect(res).toEqual(res)` on [line 42](../crates/lintpile-smells/src/patterns/tests/ts-smells.ts#L42). The `ruleid` label on line 41 made that match a test requirement.

To reproduce, copy `lintpile.toml` and `crates/lintpile-smells/src/patterns` into a fresh directory for each row, preserving their relative paths. Blank the indicated lines in both `ts-smells.ts` and `ts-smells.unchanged.ts` to preserve line numbers and golden file agreement. From each copy, run `lintpile lint-rules crates/lintpile-smells/src/patterns --format json` and `lintpile test-rules crates/lintpile-smells/src/patterns`. Then remove only `- pattern: expect($X).toEqual($X)` from the copied `ts-smells.yaml` and rerun `test-rules`.

| Lines blanked | Audit of the intact rule at `3627528` | Tests before deletion | Tests after deletion |
| --- | --- | --- | --- |
| None | No branch warning | 140 assertions passed | Exit 1, missing expected rule ID at line 42 |
| 41 | No branch warning | 139 passed | 139 passed |
| 41 and 42 | `rule-audit/branch-witness` for `any[2]` | 139 passed | 139 passed |

All three audits exited 0. The labeled `toBe` call at line 40 exercised the same rule in every run. Its assertion could not detect the loss of `toEqual`.

When repeating this experiment, record the revision and compare the warnings separately from the assertion counts. An audit that reports `branch-unasserted` in the second row supersedes the historical “No branch warning” result. The deletion can still pass the tests.

Credit a positive only when it passes originally and fails after deletion for the same rule, fixture and target line. Check all eligible fixtures before concluding that only unlabeled matches changed. A change in diagnostic details alone may leave a labeled assertion passing. Unchanged diagnostics can also mean another alternative covers the same input. A variant that fails to compile gets `branch-invalid` and supplies no coverage evidence.

## Two observed failures

On the dirty Windows worktree at cd985d9, a text inventory of the 26 YAML rule IDs under rules found at least one positive and one negative directive naming each ID. This counts references only. The following probes used the debug CLI, isolated temporary files, VCS disabled and uncached checks.

### A fixture can supply its own trigger

Load this synthetic rule from a local rule directory.

```yaml
id: demo/debug
language: Python
severity: warning
message: Check this call
rule:
  pattern: trace()
lintpile:
  triggers: [debug]
```

```python
# ruleid: demo/debug
trace()
# ok: demo/debug
other()
```

The [fixture runner](../crates/lintpile-engine/src/rule_tests.rs) passed both assertions. The [prefilter](../crates/lintpile-smells/src/lib.rs) searches the entire file, including comments. A separate file containing only the call yielded zero findings. Removing only the trigger restriction restored one demo/debug finding at line 1. All three invocations exited 0 under the sample policy.

The updated `test-rules` rejects this example at line 2. It masks directive text in a copy while preserving byte offsets and line endings. It compares complete YAML diagnostics with and without literal triggers under the same path, language and target gates. Normal assertions and golden checks still use the original. Another unrelated line can supply a trigger, so isolate tricky positives. Retain independent expected results because both modes can agree on the wrong answer.

### Identical syntax can evaluate differently

Before the operand constraint, the [Python assertion rule](../crates/lintpile-smells/src/patterns/python-smells.yaml) reported one high-confidence finding at line 1 for each of `assert n == n` and `assert next(it) == next(it)`. It stayed quiet for `assert n == m`. These were separate one-line files in one check. Successive iterator reads can return different values. Even a simple self-comparison can be intentional for NaN. The rule now limits repeated captures to names and simple literals, excluding interpolated strings. It reports the syntax at medium confidence, not a guarantee that equality holds. This also applies to `assert True` because confidence belongs to the whole rule. No rewrite is offered.

The same call-versus-name probe on `a8271db` matched both cases in C++ `EXPECT_EQ`, C# `Assert.Equal` and TypeScript `toEqual`. Rust `assert_eq!` matched the repeated name but not the repeated call. Track those different matchers separately in [#194](https://github.com/guykisel/lintpile/issues/194).

## Review a proposed rule

1. Show an actionable failure and its closest valid neighbor. Change one fact. If the decision stays the same, check reachability, tautologies and whether the rule claims more than the evidence supports.
2. Compare existing tools on both examples. Prefer integration when it gives [comparable feedback and reuse](principles.md#prioritize-gaps-in-coverage). If reimplementing, explain the [tradeoff](rule-authoring.md#decide-what-to-reuse). Which other rule needs this evidence? Try a case where both see the same fact but should report different things. Share policy only when the contracts match.
3. Try YAML for local syntax. Document the missing fact or deployment constraint that justifies Rust. Isolate policy from expensive integrations so the decision can run on tiny fixtures.
4. Count candidate files and matcher calls. Compare diagnostics with filtering bypassed. Measure scaling on representative data before claiming a speedup.
5. Declare [maturity and scope](rule-authoring.md#rule-maturity) for each new first-party rule. Record ownership, likely harm and evidence of frequency. Keep speculative checks advisory. Review counterexamples, maintenance cost and overlap before promotion or retirement.

## Review policy

| Layer | Evidence | Handling |
|---|---|---|
| Load | Invalid metadata, duplicate identity in the same layer, invalid patterns, invalid trigger configuration | Reject with the rule ID and definition location. Preserve intentional layered overrides |
| Test | Unknown fixture ID, dangling directive, lost match with prefilter enabled, incorrect edit bytes or a nonconvergent safe fix | Fail the authoring check with a minimized example |
| Audit | Missing positive or near miss, absent golden test for an edit, unexpectedly disabled target, undocumented override, broad high-confidence claim | Start advisory. Distinguish intentional target exclusions from an inactive test |
| Review | Side effects, behavior changes, edition differences and real-world usefulness | Require a reasoned counterexample or labeled corpus. A structural lint cannot prove semantics |

Use the [testing strategy](rule-testing-strategy.md) for native Rust checks, performance measurements and independent behavioral tests. Utility, maintenance cost and the choice of implementation remain review decisions.

### Does a native rule read the snapshot or the working tree?

`std::fs` is not the only way to consult the host. The repository's
[import policy](../lintpile.toml) also rejects `std::env::current_dir` and
`std::env::temp_dir` in rule crates. In the four native packs,
[project/snapshot-path](../crates/lintpile-cli/rules/project/snapshot-path.yaml)
flags direct probes like `file.abs_path.exists()`. For a staged deletion,
that can still see an untracked copy. Query `ctx.fs.exists(&file.rel_path)`
from a workspace check instead. The matcher recognizes field names, not
Rust types, and does not follow aliases or paths built with `join`.

Use relative keys even when the disk backend accepts absolute paths.
[project/absolute-rule-path](../crates/lintpile-cli/rules/project/absolute-rule-path.yaml)
flags `ctx.fs.exists(&file.abs_path)` and `Location::file(file.abs_path.clone())`
in the same packs. An in-memory snapshot keyed by `rel_path` can miss the
file, and a change-scoped workspace check compares primary and related
locations against relative paths. The rule checks direct arguments, not
variables assigned earlier or paths derived with `strip_prefix`.

### Who writes the report?

Return diagnostics from native packs. Even a single `println!` can invalidate
JSON output or a patch preview. [project/rule-stdout](../crates/lintpile-cli/rules/project/rule-stdout.yaml)
checks bare `print!` and `println!` calls. The [import policy](../lintpile.toml)
checks `std`-qualified forms and access to `std::io::stdout` or `io::stdout`.
Use `format!` to construct a message or `write!` into a buffer. The checks
match written names, not macro expansions or resolved aliases. The host
remains responsible for writing the report.

### Does formatting change what a native rule sees?

`project/physical-line-syntax` is repository policy, not a bundled rule.
It flags Rust `for` loops over `.lines()` and common newline splits in the
Unreal, smells and architecture packs. Run `mise run vet` locally; the same
policy runs during repository verification. Treat this as a review prompt:
line-based formats, clone windows and mapping parser positions to byte offsets
are different from recognizing C++ declarations one line at a time. Explain
intentional exceptions at the call site, not with a directory-wide exemption.
The check cannot see arbitrary wrappers or every iterator pipeline.

For syntax, reuse a parsed file and inspect the relevant nodes and operators.
Searching a whole subtree as text can still count comments or quoted operators.
Test the public entry point with otherwise unmarked files, not just a helper:

- Split tokens at legal boundaries with spaces, tabs, LF, CRLF and comments.
  Include repeated matches on one line. Avoid changing preprocessing or literals.
- Compare rule IDs, multiplicity and the source selected by each span, not just
  totals. Changing a raw-member error into an STL error is not parity.
- Pair each positive with a string, comment or similar construct that must be
  quiet. Confirm that the prefilter and target let the positive through.

### Does the rule reparse an expression it already has?

`project/expression-text-split` is a repository-only hint in the same three
packs. It recognizes `.text().split_once("==")` (also `"==="`), a local
receiver with the same literal separator, and the operator loop from
`extract_eq_string`. For the loop it compares both the receiver and separator
spellings. The [Rust local matcher](architecture.md#compose-and-test-a-local-fact)
looks back from the literal call's statement or the loop, not through its
body. This is a syntax hint: other `.text()` APIs and shadowing inside the
loop can look alike. Wrappers and intervening declarations can hide a call.

For `"mode===attack" === kind`, splitting at the first `===` selects text
inside the literal. Inspect the comparison's operator and operand nodes first.
Reading a selected literal's spelling, parsing a key/value record and checking
a cheap candidate filter are not by themselves reasons to change a rule.

Run `mise run test-rule-quality` to vary spaces, tabs, newlines and comments
in isolated Rust examples. The probe checks the byte span of each call after
a multibyte prefix and rejects matches on an unrelated receiver or raw string.

### Git fixtures in Rust integration tests

A test that runs `git init` in a temporary directory can still change the
checkout being pushed. [Git hooks inherit repository variables](https://git-scm.com/docs/githooks#_description);
changing the child working directory does not clear them. Use an isolated
fixture helper. Don't clear the parent process environment or change a hook
that intentionally reads the caller's staged index.

The repository-only [Git fixture hint](../crates/lintpile-cli/rules/project/git-fixture-env.yaml)
checks adjacent temporary directory and path bindings under `tests/`. It
recognizes a direct `.arg("init")` invocation or a local argument-forwarding
closure immediately called with `init` and optional quiet flag. Both reuse
the same temporary path check. Between the path declaration and the direct
command or closure definition, the shared matcher skips comments and bare
zero-argument calls like `checkpoint();`. An earlier statement containing a possible
self-relaunch and return makes isolation uncertain, so the hint abstains.
It doesn't resolve imports, analyze arbitrary helpers or prove a hook will
run the test. A quiet result is not proof of isolation.
