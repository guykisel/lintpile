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
- Match the [requested outcome](docs/roadmap.md#which-change-to-pick-next) before ranking issues. For shared capabilities that enable new rules, implement an analysis operation a rule can call. Use tests and audits to verify it, not as substitutes. Check claims and changes before starting.
- When a defect or new analysis exposes a [rule opportunity](docs/rule-validation.md#when-a-change-reveals-a-rule-opportunity), implement and verify improvements that fit the authorized outcome. Track worthwhile independent work separately.
- For discretionary work, recheck the gap against the tools people use today. Prefer configuring a tool or reusing its evidence over duplicating it. Feed [portfolio decisions](docs/roadmap.md#review-the-portfolio) back into work selection.
- Before writing a parser, classifier, literal list or other recurring operation,
  search by the question and example values, not just a helper name. Check the
  [capability inventory](docs/architecture.md#capability-inventory), standard
  library, dependencies and maintained alternatives. Implement only the gap.
- [Compare edge cases](docs/idioms-and-reuse.md#find-a-repeated-decision) with existing consumers. Share facts, not policy. Prefer
  deleting duplicate logic; when a bypass recurs, check Clippy and consider a
  [project rule](crates/lintpile-cli/rules/project) naming the replacement.
- For substantive recommendations and design choices, follow the
  [research and evaluation workflow](docs/research-workflow.md). Find prior work
  by symptom, challenge the approach with a counterexample and leave the next
  contributor a decision or test they can use.
- Follow the [verification table](docs/quality-standards.md) from the checkout root. Run `mise run quick` while iterating and `mise run verify` before submitting, plus applicable change-specific checks. Report gaps.
- Respect [crate boundaries](docs/architecture.md). Rule packs read through the
  provided contexts. Keep filesystem access and writes out of rule logic.
- For diagnostic changes, pair a failing example with a similar case that should stay quiet. For autofixes,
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
