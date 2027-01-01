# Lintpile guides

## Use Lintpile

| I want to… | Start here | Then check |
| --- | --- | --- |
| Troubleshoot a result | [Troubleshooting](cli.md#troubleshooting) | [Check the installed build](tech-stack-coverage.md#check-the-actual-installation) |
| Run a check or understand an exit code | [CLI guide](cli.md#running-checks) | [Did the scan cover my source?](cli.md#source-coverage-and-ci) |
| Introduce linting on an existing game | [Gate new findings](ratcheting.md) | [Staged files and shelves](vcs-inputs.md) |
| Review an automated edit | [Preview fixes](cli.md#previewing-and-applying-fixes) | [What qualifies as safe](quality-standards.md#what-qualifies-as-safe) |
| Check a studio convention | [Write a project rule](customizing-lintpile.md) | [Choose an extension](extending-lintpile.md) |
| Check game telemetry | [Find personal data](telemetry-research.md#checking-game-telemetry-for-personal-data) | [Limits of the evidence](analysis-assurance.md) |

## Change Lintpile

For a bug fix, start with [development setup](development.md#development-checks) and the [verification table](quality-standards.md). Use the guides below for the part you're changing. To check this index's local links and plain section headings, run `mise exec -- python -B scripts/check_guide_index.py` from the checkout root.

| Task | First step | Check the result |
| --- | --- | --- |
| Investigate a missed failure | [Identify the symptom](failure-catalog.md) and [affected stack](tech-stack-coverage.md) | [Challenge the match](rule-validation.md) |
| Add a built-in rule | [Choose a technique](analysis-techniques.md) and [check existing capabilities](architecture.md#capability-inventory) | [Register and test it](rule-authoring.md), then [run focused checks](development.md#check-the-rule-you-just-edited) |
| Adapt a rule to another stack | [Compare language behavior](rule-transfer.md) | [Test against independent evidence](rule-validation.md#independent-validation-sources) |
| Measure a change | [Compare pinned runs](benchmarking.md#reproducible-comparison) | [Time equivalent scans](benchmarking.md#time-a-full-scan) |
| Land or distribute a change | [Verify the combined result](concurrent-changes.md) | [Check standalone builds and packaging](vendoring-and-distribution.md) |

For test data, choose [known failures](benchmarking.md#known-problem-corpus), [games and assets](benchmarking.md#games-and-content-libraries) or [Unicode fixtures](benchmarking.md#unicode-and-string-checks). Only [scan a repository directly](benchmarking.md#scan-a-trusted-repository) if you trust its configuration.

## Understand a decision

- **Current requirements:** [Project principles](principles.md), [game development priorities](game-analysis.md) and [product acceptance cases](requirements-review.md) explain the goals. Check [capabilities and limits](cli.md#capabilities-and-limits) before assuming a goal is implemented.
- **Direction and plans:** [Engineering decisions](decisions.md) record trade-offs. The [roadmap](roadmap.md) tracks remaining work, including [studio extension design](studio-extensions.md).
- **Research:** [Evaluate a proposal](research-workflow.md) against [prior art](prior-art-and-best-practices.md), [design hypotheses](research-landscape-and-theory.md) and [counterexamples from Lintpile itself](dogfood-research.md). Examples include [FASTBuild and GameMaker](game-dsls.md), [text and search libraries](text-library-review.md) and [game CI](game-ci-research.md).
- **History:** The [December 2026 audit](project-audit-2026-12-23.md) describes one working tree. [Recheck a finding](research-workflow.md#recheck-earlier-results) before applying it to another revision.
