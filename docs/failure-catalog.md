# Investigating a failure

Start with the symptom, not the file extension. Record the last working revision, first failing stage, target, input snapshot and the action that restored it. Work backward from the consumer to the earliest **observable** difference. If both builds have identical relevant inputs, look for missing environment or runtime evidence before proposing a rule.

## Investigation routes

These are hypotheses to test, not claims of implemented coverage. Use the [stack map](tech-stack-coverage.md) to check what ships. Each row pairs a plausible failure with something that should not trigger the same diagnosis.

| Symptom | First static evidence to seek | Counterexample or missing input | Independent check and developer action |
| --- | --- | --- | --- |
| Build cannot find a prerequisite | Active BuildGraph `Requires` name or produced tag lacks a producer | Producer supplied by an include; `After` only orders selected nodes | Compare the preprocessed graph. Correct the name or activation condition |
| Editor builds, shipping fails | Path from a runtime module to an editor-only dependency | Edge exists only on the editor target | Compare target-specific UBT inputs. Move or guard the dependency |
| Link or assembly cycle | Short path back to the changed module through unchanged manifests | Two similarly named modules in different targets | Confirm the edge list with the build system. Extract a shared interface |
| Cook excludes a required asset | Reference identity, mount point and package inventory disagree | Sparse checkout, redirector or platform-specific exclusion | Compare registry and cook output for the same build. Repair the reference or staging rule |
| Missing Unity script after a move | Serialized GUID no longer resolves after the asset moved without its `.meta` | Package content missing from checkout | Compare before/after metadata in the editor. Restore the original identity, not a newly generated GUID |
| Crash after garbage collection | Lifetime depends on an untracked reference in reflected C++ | Explicit ownership elsewhere; a raw pointer can be intentionally non-owning | Review ownership and reproduce with the engine. Report the suspect declaration, not a proven crash |
| Frame hitch | Synchronous load reachable from a hot callback | Deferred work, a warm cache or a different bottleneck | [Check the call shape](analysis-techniques.md#worked-example-a-hitch-during-tick), then profile before recommending a scheduling change |
| Save no longer loads | New closed variant missing from an unchanged decoder | Open registry or version-aware migration | Compare schemas and round-trip a trusted old save. Update the migration and test |
| Setting appears ignored | Duplicate scalar after applying the correct config layers | Ordered list operations or intentional platform override | Compare the effective value on target. Remove only the unintended override |
| Missing text or formatting failure | Translation lacks a required named argument or plural branch | Locale-specific reordering or escaped braces | Compare with the actual formatter and fallback chain. Repair the translation |
| Private data in analytics | Identifying value flows into a serialized event field | Same field name, different source; approved transformation | Inspect a synthetic payload at the sink. Remove or transform the field without logging real data |
| CI passes despite known defect | Missing target, rule override, ignored file, unsupported bytes or stale result | Intentional shadow policy can permit a finding | Run a positive under the same policy, inspect source coverage, then isolate routing from enforcement |
| Fix breaks an unchanged consumer | The consumer embeds exact bytes or depends on evaluation order | An edit can parse and converge but change behavior | Compare consumer output before and after. [Withhold or downgrade the edit](quality-standards.md#autofix-techniques) |

## Worked route: a missing producer

Suppose packaging fails because `Cook` asks for `Compile`. A string search finds the name. That is not enough: the producer may be disabled. Keep the consumer active, vary just the producer condition and compare the extracted edge to the [engine's active graph](game-ci-research.md). Then replace `Requires` with `After`. Epic's [element reference](https://dev.epicgames.com/documentation/en-us/unreal-engine/buildgraph-script-elements-reference-for-unreal-engine) makes ordering conditional on selection; don't invent a required dependency. An unresolved substitution is a third outcome, not proof of absence.

If the failure depends on a private task assembly, a missing graph fragment or execution time, record what is missing. A better export, a build test or a profiling step may solve the problem more reliably than another lint.

## From investigation to a decision

1. Identify [available evidence](tech-stack-coverage.md), [analysis techniques](analysis-techniques.md) and [existing implementation hooks](architecture.md#capability-inventory). Identify a cheaper existing check before adding one.
2. Check [sibling languages](rule-transfer.md), then select an [independent reference](rule-validation.md#independent-validation-sources). Search the [error taxonomy](rule-validation.md#why-a-rule-can-be-wrong) for a case that would disprove the claim.
3. Keep a failing example, a quiet near miss and an incomplete input. Verify the active rule, exact location and proposed action. Review [fix safety](quality-standards.md#autofix-techniques) separately.
4. [Find representative inputs](benchmarking.md#finding-a-corpus), [review usefulness](rule-portfolio.md#review-a-deployed-rule) and record the decision in the existing issue. Add a row here only when a new symptom or counterexample changes how to investigate it.
