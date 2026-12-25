# Studio extensions without a permanent Lintpile fork

Design proposal and local verification, 2026-12-23. The design goal is a useful default binary plus independent choices for rules, engine data, source control and presentation. A studio should be able to maintain all four privately, contribute selected components upstream, or change that decision later. No central plugin registry or network service should be required.

## What works today

| Need | Current path | Limitation |
|---|---|---|
| Private syntax rules | [YAML loader](../crates/lintpile-smells/src/lib.rs) combines built-ins with ordered local directories. | Uses the supported parser languages. Missing directories are skipped. |
| Unreal fork | [Reflection aliases](../crates/lintpile-core/src/config.rs) are consumed by the [Unreal C++ checker](../crates/lintpile-unreal/src/cpp/mod.rs). | Only the modeled macros are configurable. Aliases do not describe arbitrary fork behavior. |
| In-house engine | Implement [Linter](../crates/lintpile-core/src/rule.rs) in a private Rust crate. A small downstream binary can register it alongside built-ins through [run_app](../crates/lintpile-app/src/lib.rs). | Requires a custom build. Pin a workspace revision and check [packaging status](vendoring-and-distribution.md) before relying on registry releases. |
| Custom VCS | [Engine::run](../crates/lintpile-engine/src/lib.rs) accepts a [VcsProvider](../crates/lintpile-vcs/src/lib.rs). | The provider kind and CLI choices are closed enums. Providers advertise staged input capabilities separately. A downstream adapter can supply a [complete proposed submission](vcs-inputs.md#offline-manifests) to the engine. |
| Custom presentation | Transform JSON, agent JSON or SARIF in a downstream tool. A custom host can consume the engine result directly. | [Report dispatch](../crates/lintpile-output/src/lib.rs) uses a fixed list. See the [agent v2 migration](../README.md#source-coverage-and-ci). |

### Reproducing a private override

Use a scratch project with this configuration. Explicit directory lists replace inherited lists, so include any existing local directory that should remain active.

```toml
[linters.yaml]
use_builtins = true
rule_dirs = ["studio", "project"]
```

Place this example in a YAML file under the studio directory and check a Rust file containing `fn main() { studio_probe(); }`.

```yaml
id: studio/probe
language: Rust
severity: error
message: Studio policy
rule:
  pattern: studio_probe()
lintpile:
  category: correctness
  confidence: high
```

With the default optional-directory policy, the debug CLI produced these results. To require the studio layer, restrict replacements or inspect the winning source, see [rule loading](rule-authoring.md).

| Experiment | Finding | Exit |
|---|---|---|
| Only a nonexistent rule directory configured | No probe diagnostic | 0 |
| Studio example above | Studio policy | 1 |
| Same ID in the later project directory with a changed message | Project policy only | 1 |
| Two copies of that ID inside the project directory | Duplicate ID configuration error | 2 |
| Studio rule without the lintpile metadata block | Error severity with default smell category | 0 |

The last case follows the [default category policy](../crates/lintpile-core/src/config.rs). Choose the accurate category and set enforcement explicitly. A custom report must preserve the process exit status independently of its own success. A green run alone cannot prove a private pack loaded.

For a fork adding wrappers alongside stock macros, keep the original names in arrays:

```toml
[linters.unreal.aliases]
property_macros = ["UPROPERTY", "STUDIO_PROPERTY"]
reflected_type_macros = ["UCLASS", "USTRUCT", "STUDIO_CLASS"]
```

## Proposed extension contracts

Keep the existing default packs and five output formats available without configuration. Add capabilities independently. A studio using only a custom report should not have to compile a private engine pack or host a plugin service.

1. **Pack registration.** Give each provider a stable ID, version, supported interface range, configuration schema and declared inputs. Reserve namespaced IDs for private rules. Show winning and overridden definitions with origins in rule inspection. Allow projects to mark specific packs required and fail clearly when absent or incompatible. Preserve existing optional directory behavior. Detect accidental ID collisions and require explicit replacement in the proposed strict mode.
2. **Engine data.** Accept versioned inventories from trusted CI jobs, vendor tools or in-house exporters. A minimal record identifies the producer and version, engine fork, source snapshot, target, completeness and facts with locations. An in-house engine can export resource IDs, references, build actions and staged files without sharing its parser. Validate input locally. Keep unknown fields confined to explicitly namespaced extension configuration and validate that configuration through its owning pack.
3. **VCS providers.** Register a provider ID and factory independently of CLI enums. Ask for capabilities such as inventory, pending snapshot, historical comparison, exact bytes, file modes, change hunks and edit preparation. Use `VcsProvider::submission` for exact staged inputs. A read-only provider is useful by itself. Never substitute working files for unavailable shelf bytes. Explicit write intent and provider permission are both required for fixes.
4. **Reporters.** Supply an immutable, versioned report after filtering and policy evaluation. Include rule metadata, related locations, normalized findings, coverage, fix status and the actual policy outcome. Omit snippets by default for external consumers. Allow separate sinks for the terminal, an artist-facing editor panel and a CI artifact from one run. Preserve deterministic ordering and keep stdout reserved for the selected primary format. Make required sink failures explicit. Optional sink failure cannot erase a blocking result.

Prefer data files and linked Rust implementations first. A studio can also generate or consume those files in C#, Python or another language. If direct external processes become necessary, use a versioned request/response protocol, explicit installation outside untrusted project configuration, bounded input and output, cancellation and capability negotiation. Never execute code merely because a checkout contains a manifest. Treat linked code as trusted. Process separation alone does not sandbox a tool.

### Correctness and privacy

- Include pack version, private settings, rule content and relevant imported evidence in analysis cache keys. The current default native cache key is the linter name. Override it for additional inputs. Changing only a report theme must not invalidate analysis.
- Make missing, stale or partial inputs visible. Test required and optional behavior separately. Keep private rule IDs, file paths, diagnostic messages and vendor reports local by default, including traces and telemetry.
- Keep rule crates read-only and independent of the CLI and vendor SDKs. Use shared diagnostics and fix validation. Start imported findings as report-only. Preserve stable IDs and document any baseline migration before moving a rule upstream.
- Ship a public sample pack, fixture VCS and reporter using invented data. Test with the stock CLI and with a downstream host in a separate workspace, with networking disabled. A studio should be able to run the same conformance suite privately. Upstream contributions should use independently shareable examples and avoid requiring studio SDKs, repositories or credentials.

## Acceptance scenario

A studio keeps a private engine exporter, private YAML pack, proprietary VCS wrapper and editor integration. A proposed submission removes a texture still referenced by an unchanged level. The provider supplies the exact submission and the exporter supplies the level relationship. The rule emits one finding linking both assets. The editor shows a repair suggestion while CI receives the same finding and policy status. Replacing only the VCS, report or engine exporter should preserve the result for equivalent input. Verify that the default binary still works without any studio components.
