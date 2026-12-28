# Lintpile product requirements

These requirements guide implementation and acceptance testing. They apply when claiming the corresponding capability. They leave the storage engine, deployment model and choice of provider open. The [million-file target](large-workspaces.md#million-file-acceptance-tests) remains unverified. See the [roadmap](roadmap.md) for outstanding work.

## Make early feedback trustworthy

To evaluate [faster feedback](principles.md), reproduce a failure from a real workflow. Record where it surfaced before, where Lintpile can reliably detect it and how long each path takes. Include a valid change to check for unnecessary interruptions. State which later checks are still required.

### Report findings, coverage and policy separately

Every run should answer three questions. What did Lintpile find? Which required checks actually ran against their intended inputs? Did policy permit the change? A run can have findings and pass in shadow mode. It can also have zero findings while missing required inputs.

**Before the coverage fix.** On the dirty Windows worktree at cd985d9, a temporary project had VCS disabled, an empty fail_on_categories array, and test.py containing breakpoint() followed by LF. Run `lintpile check test.py --no-cache` with agent and JSON formats. Only the workspace text-read limit varied.

| Maximum bytes | Agent status | Exit | JSON files_skipped_large |
|---:|---|---:|---:|
| 13 | violations | 1 | 0 |
| 12 | clean | 0 | 1 |

**Implemented for required bytes, source text and declared partial inventories.** The [engine](../crates/lintpile-engine/src/lib.rs) counts selected files that at least one loaded pack identifies as expected source. It records at most one gap per file: over the read limit, classified as binary, or otherwise not valid UTF-8. The cache stores the original classification. A byte-only encoding decision does not require UTF-8. Workspace checks can return a partial inventory alongside proven findings; the [coverage gate](cli.md#source-coverage-and-ci) counts those analyses separately. A binary `.py` file leaves coverage incomplete; the same bytes in a metadata-only `.png` do not. The [agent summary](../crates/lintpile-output/src/lib.rs) reports incomplete even if there are also findings. The [regression suite](../crates/lintpile-cli/tests/regression.rs) covers exact and exceeded limits, mixed results, shadow policy, report formats, cache hits and refused baseline writes. This does not yet establish complete coverage of parsing, workspace dependencies, active rule overrides, VCS snapshots or imported evidence.

**Acceptance.** Show a reason and affected scope for unavailable analysis. An intentionally metadata-only texture can satisfy a dimensions check if the required header was read. A skipped script cannot satisfy a required source check. Make required gaps fail a strict gate, keep optional gaps visible, and preserve shadow behavior. Version any incompatible report changes. Test the same inputs with a warm cache.

### Identify the exact inputs and target

Record the requested scope, actual source snapshot, target, effective policy and relevant versions of rules and imported evidence. Distinguish staged content, shelves, workspace bytes and submitted revisions. A fresh export for a different platform is unsuitable evidence. Keep identifying details local unless an explicit export policy permits them.

**Acceptance.** Put three different versions of a file in the approved base, proposed change and working tree. Report the selected version or explicitly reject unsupported scope. Change one rule override or target at a time and check invalidation. Refuse automatic baseline reductions from incompatible snapshots. See [Perforce tests](large-workspaces.md) and [baseline limits](ratcheting.md).

### Preserve results across execution modes

For equivalent inputs, compare canonical rule IDs, relative paths, spans, related locations, occurrence counts, coverage and policy outcome. Exclude timing and machine-specific fields. A renderer may omit sensitive details without changing the underlying decision.

**Acceptance.** Delete a texture referenced by an unchanged level. Compare the affected results with a full scan using the same reporting filter. Repeat with a cold and warm cache, different worker counts, a private provider and a different reporter. Include a same-size edit with restored timestamps. Exercise the [studio acceptance scenario](studio-extensions.md#acceptance-scenario) without network access.

## Before enabling specific capabilities

| Capability | Requirement | Acceptance case |
|---|---|---|
| Private packs and integrations | Standard local checks work offline. Engine launches, external services and telemetry export require explicit enablement. Required private checks cannot silently disappear | Remove a private pack, disable networking and run a checkout containing a build script with a marker-file side effect. Surface the missing pack and leave the marker absent. [Extension design](studio-extensions.md) |
| Sensitive data | Apply a common disclosure policy before reports, tracing and export. Limit how much source is retained in caches and indexes | Inject synthetic markers into values, paths and tool errors. Inspect each destination, including failed runs and filtered findings. The current no-snippet tag covers excerpts only. [Telemetry review](telemetry-research.md) |
| Rule promotion and ratcheting | Separate advisory signals from enforceable contracts. Preserve finding identity across line shifts and document intentional migrations | Replay confirmed failures and valid lookalikes. A new duplicate cannot consume a retired allowance. Track suppression and unknown coverage separately from fixes. [Architecture checks](architecture-checks.md) |
| Incremental builds and cooks | Treat a skip recommendation as a prediction until validated for the specific toolchain and target | Compare clean and incremental outputs after a deliberate dependency edit. Withhold the recommendation on missing evidence, toolchain drift or a mismatch. [Cook experiment](unreal-cook-research.md#proposed-pre-cook-experiment) |
| Cross-platform delivery | Test the host running Lintpile separately from the target filesystem and staged product | A Linux worker detects a Windows path collision. A macOS host test checks actual local behavior. Private platform claims require corresponding studio evidence. [Toolchains](ci-toolchains.md) |

## Keep implementation choices open

Set latency and memory budgets after measuring representative machines and changes. Include startup, discovery, input reads, parsing and reporting. Track time to actionable feedback and whether the check would have prevented a real failed build. Avoid requiring a persistent text index, Docker, an LLM or a particular CI vendor. The [search measurements](change-risks-and-search.md) and [native P4 smoke test](large-workspaces.md#repeatable-local-p4-test) illustrate why these decisions can remain independent.
