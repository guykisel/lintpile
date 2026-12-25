# Challenging a rule

Follow the [rule priorities](principles.md#prioritize-gaps-in-coverage) when selecting comparisons. Show where an existing analyzer succeeds and where the proposed check adds coverage.

Start with an observable claim. For example, a Python debugger rule should identify calls to the builtin and leave comments, strings, methods and unrelated local bindings alone. Distinguish syntactic resemblance from resolved identity.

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

Compare related failure modes before adding a rule. In an isolated check, global console logging was flagged in both JavaScript and TypeScript. With a local constant named `console`, only TypeScript reported it. With a function parameter named `console`, both reported it. Each language received the same three source fragments. These examples justify reviewing scope handling before adding another logging rule. They give no estimate of prevalence.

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
