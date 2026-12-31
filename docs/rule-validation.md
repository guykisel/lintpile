# Challenging a rule

Follow the [rule priorities](principles.md#prioritize-gaps-in-coverage) when selecting comparisons. Show where an existing analyzer succeeds and where the proposed check adds coverage.

Start with an observable claim. For example, a Python debugger rule should identify calls to the builtin and leave comments, strings, methods and unrelated local bindings alone. Distinguish syntactic resemblance from resolved identity.

## When a change reveals a rule opportunity

What concrete failure could a developer prevent? Check whether an existing analyzer already catches it. Find an intentional lookalike that should stay quiet. Sometimes the best change is to narrow or retire a noisy check.

Consider a change to the fast text filter that decides whether to run a syntax rule:

- **Fix together.** If the filter requires `debugger;`, it misses a standalone `debugger` without a semicolon. If JavaScript and TypeScript share the faulty logic, correct it once and verify both. Compare filtered and unfiltered results and independently require the statement to match and `// debugger;` to stay quiet. See the [isolated examples](../crates/lintpile-smells/src/lib.rs) in `debugger_prefilters_preserve_matches_on_isolated_inputs`.
- **Track separately.** A missed Python debugger call might require resolving an imported alias. That needs different evidence and a shadowed-name control. Check existing work and ownership before pursuing it; don't bundle it with the filter fix.
- **Reject the ban.** Reporting every occurrence of the word would flag `const msg = 'debugger';`. A cheap filter can admit extra candidates; the diagnostic still needs evidence of a statement.

Use the existing review to [weigh usefulness and overlap](https://github.com/guykisel/lintpile/issues/175) and [check independent examples](https://github.com/guykisel/lintpile/issues/78). [Proposed rule maturity](https://github.com/guykisel/lintpile/issues/1346) describes validation within a stated scope. Even a well-tested rule may express a local preference. Decide separately whether to recommend it, enable it by default, block delivery or offer an automatic edit.

## Match verification to the analysis

Use the [technique registry](analysis-techniques.md) to identify the assumption most likely to fail. Write the expected result before running the rule. Separate a known negative from an input that cannot be evaluated.

| Claim | Positive and near miss | Independent check or stress case |
| --- | --- | --- |
| Syntax or binding | Direct call versus a shadowed name | Compare language symbol tables. Remove each alternative or guard in a disposable copy; a specific assertion should fail |
| Numeric or version boundary | Just over versus exactly at the threshold | Vary units, exponent and suffix. Test an unresolved variable separately |
| Graph or join | Cycle versus chain with one edge removed | Hand-enumerate edges in a tiny workspace. Edit only an unchanged neighbor between scans and compare full, scoped and warm results |
| Path or lifecycle | Leak on early return versus cleanup on every exit | Trace each branch, then add a loop, exception or ownership transfer |
| Format reader | Corrupt offset versus valid alternate layout | Compare with the producer's export. Truncate at field boundaries; unsupported input must not count as a valid parse |
| Heuristic | Accidental duplication versus intentional repetition | Blind-review a held-out project; record disagreements and usefulness separately from match correctness |

For YAML use [inline fixtures](rule-authoring.md), `mise run lint-rules` and `mise run test-rules`. For workspace claims use native memory-filesystem tests. Replay routing and policy through the CLI. Check ID, multiplicity, span, confidence and proposed edit, not just exit status. Retain minimized regressions and [evaluate on a corpus](benchmarking.md#evaluate-a-rule-on-a-corpus) before making prevalence claims.

## Choose evidence by failure mode

| Risk | Experiment | Acceptance evidence |
| --- | --- | --- |
| Overmatching or missed matches | Pair a positive with a near miss. Change receiver, scope, import alias, operator grouping or language version one at a time. | Assert exact locations and expected absences using [rule fixtures](rule-authoring.md) and CLI tests. |
| Fragile syntax assumptions | Vary legal spacing, parentheses, comments, Unicode prefixes and LF or CRLF while preserving the relevant semantics. | Preserve the rule identity and matched construct. Recompute spans for each transformation. |
| Disabled rule or stale result | Include a sentinel positive under the same configuration. Compare uncached and warm checks, then change the rule, path or target. | A clean negative has a working positive control. A changed configuration cannot silently reuse an incompatible result. |
| Weak test assertions | Use cargo-mutants on the relevant Rust implementation, or deliberately remove a YAML guard in a disposable copy. | The expected test fails for the intended reason. Review equivalent mutations separately. |
| Invalid or behavior-changing fix | Test conflicting edits, refusal cases and behavior-sensitive inputs. | Check exact bytes, parse validity, stable second run and preserved behavior. |
| Misleading corpus totals | Compare new and resolved locations, then label a sample of findings and known misses. | Report reviewed counts and selection method. Unlabeled detections cannot establish recall. |

For a YAML `any` branch, check whether losing the match breaks a specific assertion. In the [TypeScript branch experiment](rule-audit.md#does-an-assertion-protect-the-branch) at `3627528`, removing the label but keeping the `toEqual` call let all 139 remaining assertions pass after branch deletion. Restoring the label made the same deletion fail at the call. Record the rule ID, fixture and line that caught the deletion.

[Semgrep](https://semgrep.dev/docs/writing-rules/testing-rules) pairs expected detections and exclusions. [ast-grep](https://ast-grep.github.io/guide/test-rule.html) adds snapshots for match review. [cargo-mutants](https://mutants.rs/) challenges whether tests notice changed Rust behavior. For generated tests, minimize failures and retain them as named fixtures. Use bounded Kani proofs for small invariants such as edit ranges. State the bounds and excluded behavior.

## Static checks and proof boundaries

Rule loading rejects unknown Lintpile metadata fields, duplicate embedded IDs, duplicate IDs within a rule directory and empty literal triggers. Intentional overrides across configured directories remain valid. The fixture runner rejects `ok:` directives with unknown IDs or no following target line. A registered rule can still be inactive for a path or target. Pair each negative with an active positive.

One useful property is that any source matched by a rule must pass its literal prefilter. A false positive in the prefilter costs time. A false negative hides a real finding. The [YAML tests](../crates/lintpile-smells/src/lib.rs) compare complete diagnostics with and without prefilters for 40 isolated debugger examples across JavaScript and TypeScript. They also assert the expected debugger decision independently. Isolation prevents other lines or fixture annotations from supplying the trigger. This finite comparison leaves other syntax and grammars open.

For a formal check, state a precise property and input domain. Examples include nonoverlapping accepted byte edits, valid UTF-8 splice boundaries and agreement between a simplified decision function and a reference over every allowed input. Use the actual implementation where possible. A proof over a model also needs evidence that the implementation follows that model. Keep [Kani unwinding checks](https://model-checking.github.io/kani/tutorial-loop-unwinding.html) enabled. Report timeouts and unverified assumptions. Matching a syntax tree alone cannot prove runtime name binding or side-effect freedom.

## Finding valuable sibling rules

The earlier console example is superseded by the [JS and TS transfer probe](rule-transfer.md#javascript-and-typescript). Both now exclude a local constant and a simple parameter. Both still report a destructured parameter. Matching results across languages are not independent proof of correctness.

## Worked example

Using the release CLI on Windows in a temporary project without VCS, write each case to `case.py` with LF. Run `lintpile check case.py --format agent --no-cache`. Compare only `smells/python-breakpoint` and verify the check preserved the input bytes.

| Case | Expected | Observed |
| --- | ---: | ---: |
| `breakpoint()` | 1 | 1 |
| `breakpoint ( )` | 1 | 1 |
| `# breakpoint()` | 0 | 0 |
| `s = 'breakpoint()'` | 0 | 0 |
| `obj.breakpoint()` | 0 | 0 |
| Function parameter named `breakpoint`, called on line 2 | 0 | 0 |
| Direct `breakpoint = print` inside a function, called on line 3 | 0 | 0 |
| Inner function calls the outer parameter | 0 | 0 |
| Same inner function with `global breakpoint`, no module binding | 1 | 1 |

```python
def f(breakpoint):
    def inner():
        global breakpoint
        breakpoint()
```

Remove the `global` line and the call closes over the parameter. Python 3.12 [symtable](https://docs.python.org/3.12/library/symtable.html) classifies the inner reference as free without the declaration and explicitly global with it. It classifies a direct assignment in the function as local, including assignments after a call. The parameter alone was already quiet before [#189](https://github.com/guykisel/lintpile/issues/189); the direct assignment and nested global cases were not handled correctly.

The [structural rule](../crates/lintpile-smells/src/patterns/python-smells.yaml) checks parameters and direct function-body assignments and stops looking outward at a direct global declaration. It does not resolve module bindings or prove the callee is the builtin. A conditional assignment inside `if` still produces a finding despite its local classification. Track broader binding evidence in [#76](https://github.com/guykisel/lintpile/issues/76). These targeted probes do not estimate population accuracy.

## Independent validation sources

Choose a reference that can contradict the implementation. A second script reading the same extracted edges only tests graph logic; it cannot find omitted edges. Record the version, options, target, input identities, observable property and known blind spots. Use synthetic projects when execution is needed. Keep untrusted corpora inert.

| Claim | Independent evidence | Compare | What it cannot establish |
| --- | --- | --- | --- |
| Python binding | [Language rules](https://docs.python.org/3.12/reference/executionmodel.html#resolution-of-names) and CPython `symtable` | Local, free and global references at the failing scope | Runtime monkey-patching or actual call frequency |
| Debug or logging call | [Ruff and ESLint comparison](rule-transfer.md) plus a controlled receiver | Statement, resolved reference and call separately | Another linter's policy is not ground truth |
| Active Unreal task and dependencies | Matching UAT [graph listing, preprocessed XML and schema](https://dev.epicgames.com/documentation/en-us/unreal-engine/how-to-use-buildgraph-for-unreal-engine) | Same options and assemblies; compare selected nodes, required edges and task attributes separately | Successful execution or access to all studio tasks |
| Package references and cook | [Asset Registry export and cook result](unreal-cook-research.md) for the exact content revision | Resolve mount points and distinguish reference kinds and target | A header import is not necessarily a runtime load or cook failure |
| Unity asset identity | [Unity metadata contract](https://docs.unity3d.com/6000.0/Documentation/Manual/AssetMetadata.html) and editor inventory before/after a move | Asset and sidecar GUID pairs, including package roots | A missing local file alone cannot prove a broken project |
| Module boundary | Build-system projection such as `cargo metadata --format-version 1 --locked --offline` on a trusted prepared workspace | Compare resolved package IDs, edge kinds, target and features, not manifest spelling | Offline dependency failure gives no negative evidence; build graphs differ from source imports |
| Binary offset or format version | Independently encoded boundary bytes and a known-good producer or format reader | Field values, byte offsets, rejection class and version | An implementation and fixture generator sharing the same layout can both be wrong |
| Safe transformation | [Trusted consumer tests](quality-standards.md#what-qualifies-as-safe) before and after | Exact bytes, parse, evaluation order, output, exceptions and second pass | A successful parse or compilation alone cannot prove equivalence |

If references disagree, reduce to one differing fact. Check versions, effective policy and the unit being counted first. Keep the disagreement visible if the actual consumer cannot be consulted. Do not label it by majority vote.

## Why a rule can be wrong

Classify the first stage that diverged. A false positive makes an unwarranted claim; a false negative misses a known in-scope defect. Keep out-of-scope cases, incomplete inputs, duplicate reports, poor guidance and wrong locations separate from those two labels.

| Failure mechanism | Overreport or apparent miss | Smallest discriminating test |
| --- | --- | --- |
| Discovery or activation | Tiled XML routed as TSX; engine rule silent without a target | Hold bytes fixed, change only path or target and inspect `context` and `explain` |
| Missing evidence | Sparse sample suggests a missing asset; oversized source looks clean | Restore the omitted neighbor or change the read limit; inspect coverage |
| Candidate filter | Annotation supplies the only trigger, hiding a real miss | Isolate the file, mask directives and bypass the prefilter |
| Grammar or recovery | Comment or string mistaken for code; valid alternate syntax skipped | Inspect the parsed node and vary only delimiters, version or formatting |
| Binding and dispatch | Local shadow mistaken for builtin; imported alias missed | Swap a direct use for a parameter, destructuring, alias or overload |
| Value semantics | Rounded threshold, flags or units change a boundary decision | Test just below, at and above the threshold plus an unknown expression |
| Execution path | Deferred callback reported as immediate; early return missed | Contrast an invoked lambda with a queued one and trace each exit |
| Identity and joins | Same basename resolves to the wrong producer; renamed dependency vanishes | Use two targets with identical labels but distinct IDs, then rename only one |
| Snapshot or cache | Warm scan retains a resolved issue or drops a new one | Compare uncached and warm on identical bytes, then mutate one dependency or override |
| Reporting or policy | Correct match suppressed, duplicated, misplaced or not blocking | Inspect raw occurrences, spans, suppressions, baseline and enforcement separately |
| Intent and usefulness | Real log in a tutorial treated as shipping code | Compare demo and release paths and ask who could act on the report |

Retain the minimized pair under the owner's tests when fixing a rule. Record the failure stage, expected result, actual result, confidence and missing evidence with each [reviewed sample](benchmarking.md#evaluate-a-rule-on-a-corpus).
