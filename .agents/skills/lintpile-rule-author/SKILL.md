---
name: lintpile-rule-author
description: Use when adding or changing a lintpile YAML rule or native rule pack and its fixtures.
---

Check the [capability inventory](../../../docs/architecture.md#capability-inventory) for an existing context, reader or test harness. For substantial rules, [record what to reuse or keep local](../../../docs/rule-authoring.md#decide-what-to-reuse) and why.

1. Read docs/rule-authoring.md and inspect a neighboring rule and its tests. Check for duplicate IDs. Prefer structural YAML for syntax, and native rules for workspace or semantic checks.
2. Start with a failing ruleid fixture and nearby ok cases including strings, comments and lookalikes. Add a .fixed golden for edits and apply the lintpile-autofix-review workflow.
3. Register new YAML files in BUILTIN_RULE_FILES. For a native pack, follow [the development guide](../../../docs/development.md#adding-rules-and-standalone-linters) for layering, CLI features and standalone packaging.
4. Run mise run test-rules while iterating. Confirm the expected rule ID and span, then run mise run verify. Include mise run features for new packs.
