# Static analysis experiments

Start with two questions. Can the validator tell whether a BuildGraph node runs? Can a structural rule tell whether a C++ literal exceeds a studio threshold? Both need value interpretation, but their languages and evidence differ. Test each in its own pack before sharing code.

## Evidence check

**Reproduced on Windows.** The original revision `5b9bee1` is an ancestor of `0c5df64`. The intervening Perforce change left the YAML and Unreal packs, fixtures and dependency lock unchanged. On that target the four BuildGraph cases and seven C++ probes below produced the same exit codes and matching lines. The Git regression `scoped_cycles_use_unchanged_manifests_and_filter_unrelated_findings` also passed. Comparison with Unreal's own preprocessor remains unverified because the probes used only the Vetkit CLI.

## Establish the active graph

The [inactive node probe](../game-ci-research.md#inactive-node-probe) produced both a missed dependency and an erroneous warning. Start with literal conditions. For each target, classify a node as active, inactive or unresolved. An unresolved producer could satisfy a requirement. Preserve that gap instead of declaring the reference missing. Compare active nodes and required edges with Unreal's preprocessed output for each invocation before extending this to macros or platform sets.

## Separate matching from numeric interpretation

On Windows at `5b9bee1`, the debug CLI used ast-grep-config 0.51.4 and tree-sitter-cpp 0.23.4. Set workspace VCS to `none`, disable built-in YAML rules and set `rule_dirs = ["rules"]` under `[linters.yaml]`. Save this rule in that directory and run `vetkit check a.cpp --no-cache --format agent`.

```yaml
id: demo/sleep
language: Cpp
message: Inspect the sleep duration
severity: warning
rule:
  pattern:
    context: "void f() { FPlatformProcess::Sleep($SECONDS); }"
    selector: call_expression
constraints:
  SECONDS:
    kind: number_literal
```

```cpp
void A::Tick(float dt) {
FPlatformProcess::Sleep(0.001f);
FPlatformProcess::Sleep(0.016f);
FPlatformProcess::Sleep(0.020f);
FPlatformProcess::Sleep(delay);
}
```

The contextual pattern reported lines 2–4 and exited 0 under warning policy. Removing the constraint added line 5. A bare `pattern: FPlatformProcess::Sleep($SECONDS)` loaded but matched nothing. See [ast-grep's parsing context](https://ast-grep.github.io/guide/rule-config/atomic-rule.html). In separate trials, `float_literal`, a constraint key of `$SECONDS` and a `gt` predicate each failed to load with exit 2.

The example matches calls in any function. Adding the [existing Tick rule's enclosing scope](../../crates/vetkit-unreal/rules/unreal/unreal-cpp.yaml) excluded a different function and a deferred lambda while retaining an immediately invoked lambda.

For a proposed advisory policy of more than 16 ms, compare a native check with a reusable literal predicate. Define whether the policy compares written decimal values or rounded runtime values. For written values, require findings on `0.020f` and `2e-2f`, keep `0.001f` and `0.016f` quiet and classify `delay` as unknown. Verify spans and leave the call unchanged. A numeric threshold alone cannot justify deleting a wait.

## Compare two snapshots

Try a closed enum that gains a member while an unchanged save codec still handles only the previous set. Resolve both versions against the same policy and target. Compare member identities and handled cases before filtering by changed paths. Point to the new member and the unchanged consumer. A line move, explicit version migration or intentionally open registry should stay quiet. Record incomplete coverage when a required input is missing. See [change risks](../change-risks-and-search.md).

Keep extraction in the owning pack. A candidate fact records its identity, source span, snapshot, target and coverage. For example, a BuildGraph task name needs the applicable assembly set to resolve its registration. A missing studio assembly leaves the result unknown. Test a second consumer before adding a shared contract to core.

## Decide what deserves more machinery

| Question | Smallest comparison | Reason to stop |
|---|---|---|
| Does a blocking operation run during Tick? | Compare direct matches with one resolved synchronous helper. Show both call sites. Check deferred callbacks and unrelated overloads against [Clang's effect model](https://clang.llvm.org/docs/FunctionEffectAnalysis.html). | Ambiguous dispatch cannot establish a call chain. Reachability alone cannot establish frame time. |
| Would an index or incremental queries help? | Measure discovery, staged reads, parsing and repeated joins separately under the [benchmark protocol](../benchmarking.md). Compare cold, warm and uncached diagnostics after edits, renames and deletions. | Stop if coverage or spans differ, or reuse costs more than recomputation. See [cache probes](../incremental-analysis.md). |
| Would Datalog simplify a recursive query? | Compare a real cross-pack query with typed Rust indexes. Retain the existing strongly connected component algorithm as the cycle baseline. | A chain of N nodes has N−1 edges but N(N−1)/2 reachable pairs. Avoid materializing all pairs to answer a cycle question. |
| Can repository conventions suggest useful rules? | Adapt [PR-Miner](https://cs.brown.edu/courses/cs295-11/2007/PRMiner.pdf) to one API pair. Deduplicate generated copies, hold out later changes and have reviewers classify exceptions. | Keep candidates out of CI until they outperform a manual baseline on reviewed examples. |
