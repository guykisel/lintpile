# Lintpile telemetry and static analysis research

Evidence and proposals, 2026-12-23. Companion to the [game CI research](game-ci-research.md) and [benchmark protocol](benchmarking.md).

## What was measured

An uncached debug self-check in this worktree scanned 84 files with eight suppressed findings, zero baselined findings and no emitted issues. It took 177 ms elapsed and recorded 1,134 ms of accumulated YAML work across workers. A separate uncached trace took 169 ms. These observations demonstrate instrumentation behavior. They do not establish release performance.

The [YAML evaluator](../crates/lintpile-smells/src/lib.rs) records a rule ID on each debug span and records shared AST parsing separately. The [tracing setup](../crates/lintpile-telemetry/src/lib.rs) defaults to info for traces. The [summary](../crates/lintpile-app/src/trace_summary.rs) groups by span name. Enabling YAML debug spans produced one summary row for 87 calls. Pairing the raw begin and end events by thread and retaining the opening rule field gave the following breakdown.

| Rule | Calls | Cumulative ms |
|---|---:|---:|
| smells/rust-dbg-macro | 34 | 125.21 |
| smells/rust-todo-macro | 34 | 98.31 |
| smells/rust-tautological-assert | 19 | 75.66 |

Reproduce locally in a fresh PowerShell session. The filter limits this capture to YAML detail and warnings. Treat traces as local data because they can include paths.

```powershell
$trace = Join-Path ([IO.Path]::GetTempPath()) "lintpile-smells-$([guid]::NewGuid()).json"
mise exec -- cargo run --quiet -p lintpile-cli -- check --no-cache --stats
$env:LINTPILE_LOG = "warn,lintpile_smells=debug"
mise exec -- cargo run --quiet -p lintpile-cli -- --trace-perf $trace check --no-cache
mise exec -- cargo run --quiet -p lintpile-cli -- trace-summary $trace --format json
```

## Proposed capture design

1. Provide one local profiling switch with an independent trace filter. Preserve stderr verbosity. Retain opening arguments on nested per-thread begin/end events and handle complete events and older traces. Report count, total, p95 and max by rule. Keep shared parse and native pack timings separate.
2. Add optional OTLP support in the telemetry crate with feature forwarding through the shared runner and binaries. Require explicit user or CI opt-in outside repository configuration. Keep minimal builds and ordinary checks offline. Start with one sanitized run span for check or fix. Record elapsed seconds, bounded scope and outcome labels, file counts, cache, suppressions, baseline matches, diagnostics and edits.
3. Preserve existing local JSONL and Chrome output. Avoid exporting raw spans, source, diagnostics, paths, arbitrary rule IDs or unique fingerprints by default. Check automatically attached resource attributes too. Never place credentials in project files. Avoid one exported span per rule per file in a large game project.
4. Use [OTLP endpoint semantics](https://opentelemetry.io/docs/specs/otel/protocol/exporter/) for base and signal-specific URLs. The [Rust HTTP exporter](https://docs.rs/opentelemetry-otlp/latest/opentelemetry_otlp/) supports blocking HTTP and background batch processing. Bound transport and [provider shutdown](https://docs.rs/opentelemetry_sdk/latest/opentelemetry_sdk/trace/struct.SdkTracerProvider.html). Test actual wall time and delivery with a local receiver, unavailable endpoints and slow responses. Preserve stdout and exit codes 0, 1 and 2. Measure binary size, disabled overhead and short-process loss.

## Checking game telemetry for personal data

The opt-in [C#](../examples/telemetry-privacy/privacy-rules/csharp.yaml) and [Python](../examples/telemetry-privacy/privacy-rules/python.yaml) rules scan your project's source locally. They require no live telemetry or player data. For example, `Activity.Current?.AddTag("contact", player.PhoneNumber)` and `span.set_attribute("other", player.email)` warn even when the key hides the purpose of the field. A verification Boolean such as `player.email_verified` stays quiet.

**Use in another project.** Copy the [privacy-rules directory](../examples/telemetry-privacy/privacy-rules) into the project root. Append `"privacy-rules"` to the existing `[linters.yaml]` rule_dirs array in lintpile.toml, preserving other rule directories and builtin settings. If you have no YAML configuration, add the following.

```toml
[linters.yaml]
use_builtins = true
rule_dirs = ["privacy-rules"]
```

Run `lintpile check` from that project. To try the isolated sample from the Lintpile checkout, run these commands. The sample disables builtins to isolate the two rules. Expect nine passing assertions and four intentional warnings.

```sh
lintpile --config examples/telemetry-privacy/lintpile.toml test-rules tests
lintpile --config examples/telemetry-privacy/lintpile.toml check --no-cache
```

**Scope.** These are advisory syntax checks for direct reads of Email and PhoneNumber in two-argument C# SetTag/AddTag calls and email and phone_number in Python set_attribute calls. Unrelated methods with those names can match. Aliases, event dictionaries, wrapper calls, default enrichers, unrelated field names and runtime values can escape detection. Adapt the names and [fixtures](../examples/telemetry-privacy/tests) to your studio. No fix is applied automatically.

**Report handling.** A reported rule tagged `no-snippet` disables source excerpts for its whole file in human and agent output, including other findings in that report. Keep messages, hints and fixes free of captured data. Paths and diagnostic fields remain visible. A suppressed or filtered finding cannot trigger this protection. This is not a general redaction filter.

### Extending coverage

Start with the information a team has explicitly classified, such as a private account email or player-authored message. Compare that classification with the fields approved for a particular destination. A name like `user` or `id` alone is weak evidence.

| Evidence | Suggested handling |
|---|---|
| A declared private field is passed directly to a known analytics call or an event default that forbids it | Point to the declaration and the assignment. Eligible to block under an explicit studio policy. |
| A known helper copies the field into an event object that is subsequently recorded | Track the assignment through local aliases and the documented wrapper. Report the relevant locations once. |
| An event includes a free-form exception, full URL, filesystem path, player name, persistent identifier or serialized object | Request review when the payload or policy is uncertain. A field name or a hash does not establish anonymity. |
| A field holds an approved count, Boolean, enum or coarse duration bucket | Keep quiet when the value and destination meet the contract. For example, distinguish an email address from a Boolean recording whether verification succeeded. |
| A dynamic SDK, unmodeled helper or runtime enrichment determines the payload | Mark coverage incomplete. Verify the actual serialized event with synthetic data in an isolated test. |

Start with exact structural matches for a studio's named APIs. Add local data flow for assignments and simple wrappers only when needed. Apply the check to event names, values, log fields, metric dimensions and span attributes. Treat shared context separately. Unreal's [SetDefaultEventAttributes](https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/Analytics/IAnalyticsProvider/SetDefaultEventAttributes?lang=en-US) applies attributes across events. [Unity's event definitions](https://docs.unity.com/en-us/analytics/events/custom-event) supply parameter names and types that a studio can enrich with allowed data categories. A string type alone cannot establish a permitted use.

**Validation.** Use invented sentinel data and a local capture adapter. Test a direct field, a renamed variable, a field overwritten before submission, an unrelated method with the same name, a global default, and an approved aggregate. Exercise failure and verbose paths. Inspect serialized output after SDK enrichment and before transport. Static checks cannot prove what a remote service receives or determine regulatory compliance.

**Avoid reproducing the data.** Omit raw values and snippets at the diagnostic boundary. Lintpile's [human and agent renderers](../crates/lintpile-output/src/lib.rs) can reconstruct source lines from a location, so sanitizing only the message is insufficient. Use a synthetic sentinel to test terminal output, JSON, SARIF, agent output, traces and metrics. The [engine](../crates/lintpile-engine/src/lib.rs) records the workspace root and file paths in local spans. [JSONL metrics](../crates/lintpile-telemetry/src/lib.rs) include slow file paths when present. These paths can identify a workstation user. Keep local profiling separate from any future remote export and allow only approved aggregate fields. See [OpenTelemetry data minimization](https://opentelemetry.io/docs/security/handling-sensitive-data/).

## Measuring rule value

[Run metrics](cli.md#where-did-the-findings-go) include `rule_occurrences` in JSONL and in the Rust API. A missing field in older logs means unknown, not zero. Counts describe the initial scan, not later fix passes. The [file cache](../crates/lintpile-engine/src/cache.rs) retains consumed rule IDs and counts, not suppressed messages. An entry with a suppression total that the breakdown cannot explain is a miss. A hit supplies no file-rule timing sample. Workspace checks still run.

For a comparable cohort, count policy-eligible occurrences, inline suppressions, baseline matches and emitted occurrences. Report denominators explicitly and mark missing samples unavailable. Count offered fixes, applied edits, refused edits and verified resolutions independently. A disappeared finding can reflect changed scope, configuration, a deletion or incomplete analysis. Suppressions alone cannot measure false positives or prevented production bugs.

## Sources and decisions

- [Awesome Rust](https://github.com/rust-unofficial/awesome-rust) and [Static Analysis](https://github.com/analysis-tools-dev/static-analysis) supplied candidates. [Criterion](https://github.com/criterion-rs/criterion.rs) is worth evaluating for isolated regressions. Consider [Salsa](https://github.com/salsa-rs/salsa) only after measuring repeated workspace recomputation. Lintpile already uses petgraph in BuildGraph.
- [Google's Tricorder experience](https://abseil.io/resources/swe-book/html/ch20.html) supports feedback and a target below 10% effective false positives. It does not establish a universal 10–15% abandonment threshold or justify disabling checks automatically based on suppressions. Review noisy rules in shadow mode.
- [ESLint rule timing](https://eslint.org/docs/latest/extend/stats) and [bulk suppressions](https://eslint.org/docs/latest/use/suppressions) provide existing precedents. [Infer CI](https://fbinfer.com/docs/next/steps-for-ci/) compares baseline and proposed reports. [Reviewdog](https://github.com/reviewdog/reviewdog) separates diff filtering from analyzer execution. Preserve the full dependency context when limiting visible findings.
- [actionlint](https://github.com/rhysd/actionlint) integrates script checks for embedded commands. The transferable idea is to preserve host-file locations when another language supplies the diagnostic.
- [PLDI 2026, RICAN](https://pldi26.sigplan.org/details/pldi-2026-papers/58/Bridging-Coverage-and-Confidence-Reliable-Static-False-Alarm-Elimination-via-Input-A) reports eliminating 1,313 false alarms among 2,912 alarms across six projects in specific memory-related categories. Generalization to game content or structural rules is unproven.
- [ICSE 2026 industrial LLM triage study](https://conf.researchr.org/details/icse-2026/icse-2026-software-engineering-in-practice/72/Reducing-False-Positives-in-Static-Bug-Detection-with-LLMs-An-Empirical-Study-in-Ind) reports substantial reductions in its setting, with per-alarm processing spanning seconds to over a minute. Evaluate offline triage against labeled examples. Keep local enforcement deterministic.
