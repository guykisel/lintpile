# Research and evaluation

Use this workflow for substantive recommendations, unfamiliar failure modes, new dependencies and changes to correctness, speed or user-visible behavior. Start when a decision arises or new evidence challenges an earlier conclusion. A routine correction with an established solution can cite the existing test. Keep the effort proportional to [the decision](principles.md).

## Start with a question

Write down the decision, today's behavior and one observation that would change your mind. Search [prior art](prior-art-and-best-practices.md), [research](research-landscape-and-theory.md), [decisions](decisions.md), the [roadmap](roadmap.md), issues and recent changes by outcome. Extend the record that already asks the question. Link the parent finding and identify what is new.

Before describing a past result as current behavior, check whether the target revision contains the change. For example, use `git merge-base --is-ancestor <change> <target>` and look for equivalent changes after a squash or backport. A later revert can also invalidate the result. Run the regression or a [focused control](rule-testing-strategy.md#compare-clone-checks-across-scopes) on the target. If you cannot verify it, keep the claim tied to the revision tested.

## Compare alternatives

- Include the current approach as a baseline. Pick alternatives that test different assumptions. Compare them on the same inputs, failure modes, cost and deployment constraints.
- Inspect a pinned upstream revision. Follow the implementation into its tests, fixtures, failure handling, CI, tooling and maintenance practices. Link the relevant lines. Distinguish what documentation promises, what source shows and what you actually ran.
- Follow a reference into another project, industry practice or a paper when it suggests a different experiment. Check whether its assumptions hold here. Assess use as a development tool separately from shipping a dependency. Include licensing, installation, offline operation and ongoing maintenance.
- Stop a branch if it repeats existing evidence, has no plausible application or depends on unavailable data. Record why and what could reopen it. A source can be useful even when its implementation is unsuitable.

## Try to disprove the claim

Choose the smallest test that could expose a mistake. State the expected outcome first. Include a working control, a near miss and a counterexample that would reveal a weak test. Keep untrusted projects inert. Use controlled temporary fixtures for execution.

Record the revision, toolchain, platform, configuration, input, commands and observed results. Separate setup failures from negative results. For fixes, compare bytes, parse validity, behavior and a second run. For performance, compare equivalent outputs first and use the [measurement protocol](benchmarking.md). See [rule validation](rule-validation.md) and [quality standards](quality-standards.md).

## Close the loop

1. State what the evidence supports, the cost, remaining uncertainty and what would reverse the conclusion. Keep failed experiments and their retry conditions. Save a minimized regression or benchmark when adopting behavior.
2. Before finishing, record each distinct worthwhile follow-up in the project's issue tracker. Search closed work too. Group sources by outcome and link the parent, evidence, next experiment and pass criterion. File reproduced defects as bugs, concrete missing checks as tasks and open hypotheses as ideas. Keep redundant leads in the note. If tracking is unavailable, mark pending entries there.
3. Link reusable results from the relevant roadmap or prior-art section. Keep private identifiers and sensitive details out of shared records. A research question becomes a plan when alternatives and acceptance tests are clear. Update the decision log and architecture only when the choice is approved.
4. Start the next pass with the most consequential unresolved question. Record which tests, decisions or conclusions changed. If two consecutive passes yield no new evidence, revisit the question or wait for a new trigger.

## Short record for a PR or research note

| Field | What to capture |
| --- | --- |
| Question | Parent evidence, baseline, decision and reversal condition |
| Comparison | Pinned sources, alternatives, limitations and costs |
| Experiment | Expected control and failure, environment, commands and observations |
| Outcome | What changed, what failed and what remains unverified |
| Follow-up | Existing or new record, next discriminating test and stopping condition |

See [autofix validation](research/autofix-validation.md) for a worked example.
