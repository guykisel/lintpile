# Customize Vetkit

Start with a rule that runs in the standard CLI. The example studio has a Python helper called `cook_assets`. Calling it without a target lets a worker choose the wrong platform. The desired result is one diagnostic on the empty call, with no edits.

For examples that recommend a language idiom or point to a studio helper, see [idioms and reuse](idioms-and-reuse.md).

## Run a private rule

From the repository root, use the sample [configuration](../examples/studio/vetkit.toml), [rule](../examples/studio/studio-rules/cook.yaml) and [fixture](../examples/studio/tests/cook.py). No registration in the built-in CLI is needed.

```powershell
mise exec -- cargo run --locked -q -p vetkit-cli -- --config examples/studio/vetkit.toml explain studio/explicit-cook-target --format json
mise exec -- cargo run --locked -q -p vetkit-cli -- --config examples/studio/vetkit.toml test-rules tests
mise exec -- cargo run --locked -q -p vetkit-cli -- --config examples/studio/vetkit.toml check --no-cache --format json
```

1. **Inspect registration.** Expect a high-confidence correctness error from the YAML pack. Verify the rule ID before relying on CI. Missing directories currently get skipped.
2. **Test matching.** Expect one fixture, three assertions and exit 0. The fixture directives apply to the following line. The explicit target and string literal are negative controls. The fixture directory is relative to the configuration root.
3. **Check enforcement.** Expect one finding at line 3 and exit 1. The sample intentionally scans its failing fixture. A regular check treats the directives as comments. In a real project exclude fixtures from ordinary scans and keep running them explicitly with `test-rules`.

With a full distributed binary, replace the command prefix through the standalone `--` with `vetkit`. To adapt the example, copy the rule and fixture to a private project, change the ID everywhere, and list your directory under `[linters.yaml]` in `rule_dirs`. Keep the existing directories you still want. Configuration arrays replace inherited lists.

**Try a change.** Rename the helper in both files and update the trigger. Add an assertion for a multiline call. If a positive test disappears, remove the trigger temporarily. A trigger is safe only when every valid match contains at least one of its literals. For a narrowly scoped API, add relevant negative cases such as an unrelated module with a similarly named function. This example matches syntax and cannot establish which function a Python name resolves to.

## Choose the extension point

| Goal | Where to start | How to verify |
|---|---|---|
| Adjust enforcement | [Policy and target configuration](../vetkit.toml) and [schema](../schemas/vetkit.config.schema.json) | Check both the finding and process status. A category excluded by policy can leave an error advisory. |
| Add a private YAML rule or override | [Rule authoring](rule-authoring.md) | Inspect the ID, test a hit and a near miss, compare two cached runs with an uncached run after editing the rule. Later directories override earlier IDs. A duplicate inside one directory fails to load. |
| Support an Unreal fork | [Reflection alias example](studio-extensions.md) | Keep stock aliases when adding wrappers. Test one stock and one custom declaration against the pinned fork. |
| Analyze binary content or workspace relationships | [Linter interface](../crates/vetkit-core/src/rule.rs) and [pack assembly](../crates/vetkit-cli/src/main.rs) | Test through in-memory contexts. Change an input outside the edited file and compare scoped and full results. Use workspace tests for cross-file findings. |
| Integrate private source control | [Provider interface](../crates/vetkit-vcs/src/lib.rs) and [engine execution](../crates/vetkit-engine/src/lib.rs) | A custom host can supply a provider. The stock CLI has fixed choices and special handling for staged Git data. Test byte identity, deletes, moves and unavailable scopes. |
| Customize a report | [Output structures](../crates/vetkit-output/src/lib.rs) | Read JSON, agent JSON or SARIF in a downstream tool. Preserve policy status, test missing spans and avoid including sensitive source excerpts. |

### Example of downstream presentation

This PowerShell example writes a short list for an editor integration. It captures the status before formatting, so a successful formatter cannot hide a failing check. Run it in a script when forwarding the exit status.

```powershell
$raw = mise exec -- cargo run --locked -q -p vetkit-cli -- --config examples/studio/vetkit.toml check --no-cache --format json
$status = $LASTEXITCODE
if ($status -in 0, 1) {
    $report = ($raw -join "`n") | ConvertFrom-Json -ErrorAction Stop
    foreach ($finding in $report.diagnostics) {
        Write-Output ("{0} [{1}] {2}" -f $finding.location.path, $finding.rule_id, $finding.message)
    }
}
exit $status
```

### Private native pack or upstream contribution

For a private native pack, pin a Vetkit workspace revision and build a small host following [the CLI](../crates/vetkit-cli/src/main.rs). Supply your pack in the linter factory passed to `run_app`. Implement metadata and file or workspace checks using only the read-only contexts. Include additional analysis inputs in the cache key. Keep fixes out until you can demonstrate safe behavior and convergence. See [distribution limitations](vendoring-and-distribution.md).

For an upstream YAML addition, register new embedded files in [BUILTIN_RULE_FILES](../crates/vetkit-yaml/src/lib.rs). Verify the rule with the binary outside the checkout so a local override cannot mask a missing built-in. For upstream native packs, follow the [layer boundaries](architecture.md) and [quality gates](quality-standards.md). Share only fixtures you can redistribute. A private pack can stay entirely downstream.

## Agent-assisted customization

The portable [extend-vetkit skill](../skills/extend-vetkit/SKILL.md) can be read directly from the checkout. For automatic [Codex discovery](https://developers.openai.com/codex/skills/), copy the entire `skills/extend-vetkit` directory into the consuming project's `.agents/skills/` directory. Keep the skill with the Vetkit revision it describes. No global installation is required.

Example request: “Use $extend-vetkit to flag our Python packaging helper when called without a target. Keep the rule private, include negative controls and show whether CI blocks it.”
