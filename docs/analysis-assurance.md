# What can a check or fix establish?

State the claim, input domain, assumptions, implementation revision and evidence before assigning confidence. **A proof covers a property, not a whole rule or product.** A reliable diagnosis can have no safe replacement. Even a correct rewrite of one expression can break an unchanged consumer that depends on file bytes.

## Separate the obligations

| Obligation | Ordinary check | Additional requirement for an edit |
| --- | --- | --- |
| Mechanical safety | In-bounds spans on UTF-8 boundaries, deterministic locations, no writes | Edits respect original coordinates, grouping and overlap policy; untouched intervals are byte-identical |
| Syntax and structure | Right node, scope, dialect and parser recovery behavior | Reparse and compare intended structure, including precedence, comments and literals |
| Binding and types | Resolve the intended API, receiver and target | Preserve overloads, conversions and ownership. Removing a cast can select a different overload even when both versions compile |
| Behavior | Establish the relevant path, value, lifetime or dependency | Preserve evaluation order, exceptions, definedness and effects except for the explicitly intended change |
| Project compatibility | Use matching inventories, policy, versions and unchanged neighbors | Check consumers and build variants; verify repeat application, interruption and refusal without modification |
| Intent and usefulness | Is the report actionable here, or an intentional exception? | A developer or explicit policy defines the desired change. Tests cannot infer an unstated requirement |

## Verify a non-fixing rule

For a small [BuildGraph model](https://github.com/guykisel/lintpile/issues/227), enumerate unique names, required references and literal activation flags. Define expected missing edges independently of production extraction. Exclude macros, includes and unresolved substitutions from the proof domain. Check both directions: every reported missing reference is absent and every missing required reference in scope is reported. Compare the consumer, referenced name, multiplicity and location. A false producer condition should remove its contribution; `After` is not `Requires`.

- **Metamorphic tests:** reorder independent declarations, rename consistently or vary insignificant whitespace. Remap expected spans. Removing the sole active producer should introduce the expected finding. Do not assume order or whitespace is irrelevant in every format.
- **Mutation tests:** deliberately ignore a condition or reverse an edge in a disposable copy. Require the intended assertion to fail. Keep a minimized witness; distinguish equivalent mutations from weak tests.
- **Differential tests:** compare triggers on and off, warm and uncached, serial and parallel, and scoped versus full analysis on equivalent inputs. Check diagnostic identities and policy outcomes separately. A suppression must not hide unrelated occurrences.
- **Independent validation:** compare selected cases with the [actual consumer](rule-validation.md#independent-validation-sources). Agreement between a model and code that share an incorrect assumption is not proof of engine behavior. Unknown coverage is neither a true negative nor a passing verification.

## Verify a proposed rewrite

[Translation validation](https://github.com/guykisel/lintpile/issues/82) asks whether this specific before/after pair satisfies a contract. For a pure integer subset, specify widths, overflow, evaluation and definedness. Ask for an allowed input where results differ. Changing `(a + b) * c` to `a + b * c` gives 9 versus 7 at 1, 2, 3. A redundant-parentheses control should pass. Reject unsupported operators and effects from the model; a timeout is inconclusive. [Alive2](https://github.com/AliveToolkit/alive2) is precedent for LLVM IR, not a source-level equivalence checker for arbitrary languages.

Separately, inspect the [edit harnesses](../crates/lintpile-engine/src/autofix.rs). At `2b78ba8a74914bdc764b19298fb889f075ef43d4` the splice harness considered two edits, buffers of zero to eight repeated `a` bytes, endpoints up to ten and fixed replacements. It checked ranges, ordering and counts, not exact resulting bytes. A stronger [preservation experiment](https://github.com/guykisel/lintpile/issues/179) would use distinguishable input bytes, independently reconstruct the output and catch a wrong-offset mutant. A harness in source is not a successful proof run. Record the exact revision, bounds, solver result and [unwinding checks](https://model-checking.github.io/kani/tutorial-loop-unwinding.html).

## Report evidence without overstating it

Record which properties were proved under assumptions, exhaustively checked within bounds, independently validated per candidate, behaviorally tested or only structurally checked. Include unsupported inputs, counterexamples and stale evidence. These are overlapping forms of evidence, **not** percentages, new CLI fields or automatic permission to apply a fix. See [assurance research](https://github.com/guykisel/lintpile/issues/225), [edit techniques](quality-standards.md#autofix-techniques) and [consumer regressions](research/autofix-validation.md).

Choose the cheapest method that can disprove the claim. Compare ordinary fixtures, generated properties and bounded enumeration before adding tooling. Kani can check bounded Rust harnesses; deductive tools such as Verus or solvers such as Z3 and cvc5 are research options for precisely specified subsets, not runtime requirements. No general procedure decides behavioral equivalence for arbitrary programs. Keep a hint or require review when safety is uncertain; refuse invalid proposals.
