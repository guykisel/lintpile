# Writing and testing rules

Use YAML for local syntax and Rust for binary formats, metadata, workspace graphs or stateful parsers. Choose a stable, namespaced rule ID. Describe the observable problem, confidence and a specific remediation.

Run `mise run lint-rules` or `vetkit lint-rules tests --format json` for a private project whose fixtures live under tests. Review the [rule audit examples](rule-audit.md) before trusting a passing fixture. Test a positive case without its annotation and isolate it from unrelated triggers.

Run `mise run test-rules` for fixture changes. It compares YAML diagnostics with literal triggers enabled and bypassed on a second copy with directive text masked. A rule name in a comment can otherwise make a broken trigger pass. Keep each tricky positive in its own file when another example could supply the trigger. The comparison works at file scope and both modes can still agree on an incorrect answer.

Run `mise run test-rule-quality` for the [seeded mutations and comparison probes](rule-testing-strategy.md). Use the [rule review checklist](rule-audit.md#review-a-proposed-rule) when choosing between YAML, native Rust and an existing analyzer.

If a matcher starts repeating scope analysis or needs control flow, extract the logic into a native check. See [when to revisit YAML](decisions.md#when-to-revisit-yaml).

## Structural example

A local TypeScript rule can match a logging call with a variable argument list.

```yaml
id: team/debug-log
language: TypeScript
severity: warning
message: Review this debug log before shipping
rule:
  pattern: console.debug($$$ARGS)
vetkit:
  category: smell
  confidence: medium
  triggers: ["debug"]
  hint:
    message: Remove the log or route it through the project logger.
```

Place the YAML under a configured rule directory. Put a fixture under its tests directory with the directive immediately before the target. Use a target directive in the first 20 lines for engine-gated examples.

```ts
// ruleid: team/debug-log
console.debug(value);
// ok: team/debug-log
console.info(value);
```

- Prefer structural constraints such as `kind`, `inside`, `has` and `not`. Reserve regular expressions for names and string contents. A prefilter must be necessary for every match. Check spaces, comments and line endings.
- Register new built-in files in [BUILTIN_RULE_FILES](../crates/vetkit-yaml/src/lib.rs). Later configured directories can override earlier rules. Duplicate IDs within one directory are errors. Malformed Vetkit metadata must fail loading.
- Leave uncertain edits out. Add a companion `.fixed` file before the extension whenever output matters, including cases where a diagnostic must leave the source unchanged. Test parser validity and behavior as well as convergence.
- Run `mise run test-rules`, inspect the registered rule with `mise exec -- cargo run --locked -q -p vetkit-cli -- explain team/debug-log --format json`, then follow the [quality checklist](quality-standards.md).

## Native packs

Implement [Linter](../crates/vetkit-core/src/rule.rs), declare consistent metadata and use file-relative byte spans. Supply a stable cache key for any additional analysis inputs. Exercise workspace rules with the memory filesystem. Inline fixtures run file checks only. Add the optional standalone feature, register the pack in the [CLI](../crates/vetkit-cli/src/main.rs) and workspace policy, and verify the reduced and standalone builds.
