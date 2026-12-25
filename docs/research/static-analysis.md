# Static analysis experiments

Start with two questions. Can the validator tell whether a BuildGraph node runs? Can a structural rule tell whether a C++ literal exceeds a studio threshold? Both need value interpretation, but their languages and evidence differ. Test each in its own pack before sharing code.

## Evidence check

**Reproduced on Windows.** The original revision `5b9bee1` is an ancestor of `0c5df64`. The intervening Perforce change left the YAML and Unreal packs, fixtures and dependency lock unchanged. On that target the four BuildGraph cases and seven C++ probes below produced the same exit codes and matching lines. The Git regression `scoped_cycles_use_unchanged_manifests_and_filter_unrelated_findings` also passed. Comparison with Unreal's own preprocessor remains unverified because the probes used only the Lintpile CLI.

## Establish the active graph

The [inactive node probe](../game-ci-research.md#inactive-node-probe) originally produced both a missed dependency and an erroneous warning. **Superseded by `3da92ff`.** A literal false condition now excludes the subtree. The four cases in table order returned 0, 1, 1 and 0. The two findings had identical fingerprints and started at line 4, column 1. For each input, uncached and two cached runs agreed. The broader question remains open. An unresolved producer could satisfy a requirement. Compare active nodes and required edges with Unreal's preprocessed output for each invocation before extending this to macros or platform sets.

## Separate matching from numeric interpretation

On Windows at `5b9bee1`, the debug CLI used ast-grep-config 0.51.4 and tree-sitter-cpp 0.23.4. Set workspace VCS to `none`, disable built-in YAML rules and set `rule_dirs = ["rules"]` under `[linters.yaml]`. Save this rule in that directory and run `lintpile check a.cpp --no-cache --format agent`.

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

The example matches calls in any function. Adding the [existing Tick rule's enclosing scope](../../crates/lintpile-unreal/src/cpp/patterns/unreal-cpp.yaml) excluded a different function and a deferred lambda while retaining an immediately invoked lambda.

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

## Results from the first eight experiments

The active graph result above is the only change to default lint behavior. The remaining seven probes test the assumptions behind possible rules and infrastructure. Run them from the repository root. The [syntax controls](../../experiments/analysis_controls.py) require the standalone ast-grep CLI. The [history probe](../../experiments/analysis_history.py) requires full Git history. Neither executes sample code.

```sh
mise exec -- python experiments/analysis_controls.py
mise exec -- python experiments/analysis_history.py
```

The Windows run used Python 3.12.9 and ast-grep 0.51.4 at `3da92ff` with the research scripts added locally. The CLI checks used the equivalent pre-squash tree `00a855f` with Rust 1.100.1. No installed Unreal preprocessor or studio schema was available for comparison.

### Literal thresholds and helper calls

For the written policy of more than 16 ms, exact decimal comparison selected lines 4, 5 and 7. The variable on line 6 stayed unknown. Comparing a binary32 literal promoted to binary64 with a binary64 threshold also selected line 3 (`0.016f`). Rounding the threshold to binary32 dropped line 7 (`0.0160000001f`). A Rust control parsing the five numeric spellings as `f32` reproduced both differences. Choose written decimal semantics for this policy. Keep the experiment outside YAML until a language-specific parser covers suffixes, expressions and unsupported forms.

Following one local helper added a trace from line 8 to line 12. The unrelated class and deferred callback contributed no trace. The explicit other receiver remained unresolved and adding a second overload made both sites unresolved. The fixture uses exact owner and method spellings. It cannot resolve inheritance, overloads or dispatch in general. No Clang effect or runtime comparison was available.

### XML task calls and differential review

The synthetic Bake registration linked a required integer field and an optional string property at C# lines 4 and 5. The control accepted the omitted optional property, caught an absent field, a nonnumeric argument and an extra attribute, and returned unknown for a substitution or stale contract. Renaming Count to Size without touching XML exposed both names. This only tests a fixed declaration shape and unsigned decimal examples. Freshness is an explicit input. Real assembly identity, signed values, macro expansion and generated schema drift still need engine fixtures.

Adding Mythic to a closed enum exposed exactly one missing member in an unchanged save switch. Moving a line or updating both sides produced no delta. The fixture assumes an exhaustive contract and uses only case labels as member accesses. Open registries, versioned fallbacks and partial snapshots require independent evidence before issuing a diagnostic.

### Reuse and impact

The history probe pins `94d7af4`, before the nested Unreal rules crate. It reads 11 top-level crate manifests once, then measures extraction in memory. The graph contains 26 ordinary dependency edges with a Lintpile name. Replacing the architecture pack's core dependency with the YAML dependency changed exactly one edge pair. Every run checked edge equality against full extraction.

| Input | Full parse | Empty cache | Primed cache |
|---|---:|---:|---:|
| Unchanged | 1613 / 2442 | 1966 / 5306 | 26 / 62 |
| One edit | 1775 / 13317 | 1728 / 5310 | 178 / 210 |

Values are median / p95 microseconds over 100 serial trials after one warmup per cell, on AMD64 family 25 model 116. Incremental peak Python allocations for full, empty and primed runs were 18,718, 19,963 and 3,937 bytes on unchanged input. The edited primed run used 11,033 bytes. These exclude retained cache entries and input buffers. The prototype hashes path-associated bytes and copies the seed dictionary. It excludes filesystem I/O, persistence, diagnostics and Rust execution. The noisy timings cannot justify a persistent index.

As a separate CLI control, check B alone while changing A → B → X to A ↔ B and finally A → C with B → A. Use Unity assembly definitions with VCS disabled and caching enabled. Uncached and repeated cached runs agreed on exits 0, 1 and 0 across those states. The cycle report named unchanged A. This verifies the existing CLI cache only.

Core had ten reverse dependents. Unreal and architecture each had one. Of 42 first-parent commits, 35 changed 1–20 paths. Only one such commit touched the architecture library and one touched core configuration. The size cutoff cannot identify every generated edit. Show dependency paths and sample counts. Avoid a risk score without more history and measured rebuilds.

### Convention mining

The initial split at `14bbca6` left zero changed function trees through `94d7af4`. Moving training back to `8145491` yielded 42 distinct Python function trees and 28 new or modified trees under scripts and experiments. Deduplication uses exact AST dumps and permits related revisions of the same function.

The most frequent partner for `read_text` was `loads` in five of six training readers. Seven held-out readers produced four exceptions. Manual inspection found two YAML text mutations and two public key reads. All four suggestions were false alarms. A format-specific review requiring JSON evidence before recommending a JSON parser would have raised none on these four. One apparent pair read a log and decoded unrelated process output. Reject the name-only rule. The sample contains no established missing decode, so recall remains unknown.
