---
name: extend-lintpile
description: Customize Lintpile rule packs, enforcement, engine aliases, VCS integrations and downstream reports. Use when extending a studio deployment or contributing a tested extension to Lintpile.
---

# Extend Lintpile

Locate the active Lintpile configuration and pinned binary or source checkout. Follow the consuming project's instructions. Use the source paths below relative to the Lintpile checkout when available. With a binary alone, consult its help, generated schema, rules and explain output. Avoid assuming proposed interfaces already exist.

## Pick the narrowest working integration

- **Existing diagnostic or engine fork.** Check policy, targets, active packs and Unreal reflection aliases before writing a rule. Preserve inherited array entries that should remain enabled.
- **Private syntax rule.** Use a local YAML directory under `[linters.yaml]` with `rule_dirs`. Keep `use_builtins` enabled when layering on defaults. See `examples/studio` and `docs/rule-authoring.md`. Use a namespaced ID and structural match. Later directories override earlier IDs. A missing directory may be skipped. Validate the effective rule registration.
- **Native or cross-file analysis.** Follow `crates/lintpile-core/src/rule.rs`. Use FileContext and WorkspaceContext.fs. Carry related locations and unknown coverage. Include all additional inputs in the cache key. Test with workspace fixtures because inline tests exercise file checks only. A private downstream host can supply packs to `run_app` without adding them to the public CLI.
- **VCS and output.** Verify actual capabilities in `docs/studio-extensions.md`. The CLI provider and format lists are fixed. A custom host can pass a VcsProvider to the engine. Check snapshot bytes, workspace identity and Git-specific assumptions. For downstream reports, transform existing structured output and preserve the original check status. Keep sensitive content out of examples and reports.

Keep studio changes private unless publication was requested. For upstream work, register new built-in YAML files and verify a binary outside the checkout. Keep public tests independent of proprietary projects, accounts and SDKs.

## Prove behavior

For YAML, put `ruleid: your-pack/rule` and `ok: your-pack/rule` in comments immediately above matching and nonmatching lines. Include a near miss and a string or comment containing the trigger. Supply triggers only if one must occur in every match. For edits, add golden output, parse checks, refusal cases and second-pass convergence.

Run the equivalent of these commands with the actual configuration, ID and fixture directory. In the Lintpile repository use `mise exec -- cargo run --locked -q -p lintpile-cli --` in place of `lintpile`.

```text
lintpile --config <config> explain <rule-id> --format json
lintpile --config <config> test-rules <fixture-dir>
lintpile --config <config> check --no-cache --format json
```

Check the intended file, rule, location and policy outcome. Compare warm and uncached diagnostics when registration or analysis inputs change. Exit 0 means policy allowed the run, 1 means blocking findings and 2 means execution error. Run the host project's applicable quality checks. Report what was tested and what remains unverified.
