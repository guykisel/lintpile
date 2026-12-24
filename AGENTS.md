# Working on Vetkit

Read [CONTRIBUTING.md](CONTRIBUTING.md) for contribution expectations and
[the development guide](docs/development.md) for build commands and architecture.
The checklists below are optional Markdown references. No editor, account or
skill loader is required to read them.

## Making changes

- For substantive recommendations and design choices, follow the
  [research and evaluation workflow](docs/research-workflow.md). Check prior
  work, challenge the proposed approach with a counterexample and record
  worthwhile follow-ups before handing off.
- Use the repository's mise tasks from the checkout root. Run `mise run quick`
  while iterating and `mise run verify` before submitting. Report any skipped
  checks and platform limitations.
- For configuration changes, run `mise run schema` and `mise run schema-check`.
  For packaging or feature changes, run `mise run features`.
- Respect [crate boundaries](docs/architecture.md). Rule packs read through the
  provided contexts. Keep filesystem access and writes out of rule logic.
- Pair a failing example with a similar case that should stay quiet. For fixes,
  test exact bytes, refusal without modification, and a stable second run.
  Follow the [quality standards](docs/quality-standards.md).

## Task checklists

- [Discover rules](.agents/skills/vetkit-rule-discovery/SKILL.md),
  [author a rule](.agents/skills/vetkit-rule-author/SKILL.md),
  [validate matches](.agents/skills/vetkit-rule-validation/SKILL.md) or
  [review autofix safety](.agents/skills/vetkit-autofix-review/SKILL.md).
- [Research approaches](.agents/skills/vetkit-research/SKILL.md),
  [design an experiment](.agents/skills/vetkit-experiment/SKILL.md) or
  [compare corpus runs](.agents/skills/vetkit-corpus/SKILL.md).
- [Review dependencies and tooling](.agents/skills/vetkit-supply-chain/SKILL.md)
  or [check release readiness](.agents/skills/vetkit-release/SKILL.md).
- [Extend a downstream installation](skills/extend-vetkit/SKILL.md) using
  [the customization walkthrough](docs/customizing-vetkit.md).
