# Working on Lintpile

Read [CONTRIBUTING.md](CONTRIBUTING.md) for contribution expectations and
[the development guide](docs/development.md) for build commands and architecture.
The checklists below are optional Markdown references. No editor, account or
skill loader is required to read them.

## Making changes

- For [concurrent changes](docs/concurrent-changes.md), keep one lead responsible
  for the integrated result. Work solo on straightforward changes. When help
  is authorized, split independent questions or fixtures, agree on shared
  interfaces and check all intended changes together.
- When choosing what to work on next, [favor changes that speed up future work](docs/principles.md#accelerate-lintpiles-own-development). Look for recurring obstacles to writing, testing and dogfooding checks across projects.
- On every change and review, [look for reusable pieces](docs/principles.md#make-the-next-check-easier-to-build), including in tests and tooling. Check the [capability inventory](docs/architecture.md#capability-inventory). A private helper can be worth testing in isolation even with one caller.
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

## Encode invariants in types

- Parse external strings at the boundary. For a closed vocabulary, match the
  enum exhaustively like [version operators](crates/lintpile-core/src/version.rs).
  Keep unknown input handling in the parser and extensible keys open.
- Preserve validation across calls with private, checked types like
  [submission paths](crates/lintpile-vcs/src/submission/paths.rs). Distinguish
  same-shaped arguments when swapping them would change the meaning.
- Keep independent switches independent. Use variants carrying their own data
  for mutually exclusive states. If skipping a step is invalid, consider making
  the next operation consume the previous step’s result.
- Reuse existing types. Test boundary refusals and accepted lookalikes. Don't
  weaken checks to pass; keep necessary exceptions narrow, explain why and
  prefer `#[expect(..., reason = "...")]` for a known lint.

## Investigating a failure

Prioritize [game development failures](docs/game-analysis.md) and distinguish
[verified properties](docs/analysis-assurance.md) from untested assumptions.

Start from the [failure catalog](docs/failure-catalog.md) for symptoms and counterexamples.
Find the [stack and coverage gaps](docs/tech-stack-coverage.md), choose a
[check and technique](docs/analysis-techniques.md), then [challenge the
claim](docs/rule-validation.md) and [select a corpus](docs/benchmarking.md#finding-a-corpus).
Check whether an existing analyzer already solves it before adding a rule.

## Reviewing placement

When reorganizing a feature or reviewing a release, compare the files on disk
with what their consumers actually load. Check nearby files for the same drift.

- Compare `git ls-files '*SKILL.md'` with `.agents/skills/` and the links below.
- Check [rule packs and fixtures](docs/rule-authoring.md) against their owning
  registries. Example packs loaded by local configuration are not built-ins.
- Trace Rust modules from the crate that uses them. Check [layer boundaries](docs/architecture.md)
  and standalone builds before moving code across crates.

## Task checklists

- [Discover rules](.agents/skills/lintpile-rule-discovery/SKILL.md),
  [author a rule](.agents/skills/lintpile-rule-author/SKILL.md),
  [validate matches](.agents/skills/lintpile-rule-validation/SKILL.md) or
  [review autofix safety](.agents/skills/lintpile-autofix-review/SKILL.md).
- [Research approaches](.agents/skills/lintpile-research/SKILL.md),
  [design an experiment](.agents/skills/lintpile-experiment/SKILL.md) or
  [compare corpus runs](.agents/skills/lintpile-corpus/SKILL.md).
- [Review dependencies and tooling](.agents/skills/lintpile-supply-chain/SKILL.md)
  or [check release readiness](.agents/skills/lintpile-release/SKILL.md).
- [Extend a downstream installation](.agents/skills/extend-lintpile/SKILL.md) using
  [the customization walkthrough](docs/customizing-lintpile.md).
