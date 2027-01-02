---
name: lintpile-rule-author
description: Use when adding or changing a lintpile YAML rule or native rule pack and its fixtures.
---

Search the [capability inventory](../../../docs/architecture.md#capability-inventory) by symptom. Trace a candidate to a caller and a counterexample. If the operation fits but the rule bypasses it, fix adoption rather than adding a second helper. For substantial rules, [record what to reuse or keep local](../../../docs/rule-authoring.md#decide-what-to-reuse) and why.

Read the [rule guide](../../../docs/rule-authoring.md), inspect a neighboring rule and check for duplicate IDs. Pair a failing example with a quiet lookalike. Choose the path that matches the check:

- **Embedded YAML:** Put documents directly in [smells](../../../crates/lintpile-smells/src/patterns/) or [Unreal](../../../crates/lintpile-unreal/src/cpp/patterns/). Cargo discovers them; verify `published_yaml` outside the checkout via the CLI regression.
- **Project YAML:** Load from a [configured directory](../../../docs/rule-authoring.md#loading-extra-rules). Do not embed it.
- **File checks:** Use `ruleid:` and `ok:` fixtures. Run `mise run test-rules` for repository fixtures and verify the intended span. For edits, check exact bytes with `.fixed` or `.unchanged` and follow [autofix review](../lintpile-autofix-review/SKILL.md).
- **Workspace checks:** Use the [memory workspace](../../../docs/architecture.md#capability-inventory) to test related files together. Inline fixtures only run file checks.

For a new native pack, follow the [pack setup](../../../docs/development.md#adding-rules-and-standalone-linters). Finish with the [verification table](../../../docs/quality-standards.md).
