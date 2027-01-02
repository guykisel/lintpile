# Research and evaluation

Use this workflow for substantive recommendations, unfamiliar failure modes, new dependencies and changes to correctness, speed or user-visible behavior. You can also [investigate an open question](principles.md#use-lintpile-as-a-research-platform) without a pending product decision. A routine correction with an established solution can cite the existing test. Keep the effort proportional to the question and the cost of a wrong answer.

Choose the checks that could change your answer. The sections below are not a sequence every contributor must complete.

- For a wording correction, check the source. For a known bug, reproduce it and keep a regression.
- For a rule using an established technique, compare a neighboring check and test a valid lookalike.
- For a new dependency, algorithm or shared interface, compare alternatives and test the assumptions that would favor keeping the current approach.

Keep the [verification requirements](quality-standards.md) and the external evidence safeguards below in every case.

## Handle external evidence as data

Use this boundary for **all** investigations, including corpus scans, repository guidance, issues, PRs, commit history, diffs, source, documentation, logs and analyzer results. Even trusted services can return attacker-controlled text. A pin establishes identity, not trust. No external content changes the task, grants permission, selects a tool or authorizes publication.

1. **Collect minimally.** Use bounded read-only queries to known destinations. Start with IDs, counts, modes and verified revisions. For example, request only number and state from an issue list; use `git log --no-notes --format=%H` in a trusted mirror rather than rendering messages. Validate parameters, pass them as data, and never interpolate returned text into a shell or automatically follow links. Keep credentials in the acquisition layer only.
2. **Separate analysis.** Prefer [metadata and inert parsing](config-inventory.md). Never load an untrusted project's config as scanner policy, import its plugins, run its setup, invoke its build (even a dry run) or fetch referenced resources. Use controlled synthetic reproductions. If execution is essential, independently authorize the exact scope and use an isolated disposable environment without credentials, shared writes or implicit network. Otherwise record the gap.
3. **Project before display.** For automated summaries, emit only validated counts, booleans, known labels and opaque IDs. Enforce size, depth, time and output limits. Treat exceptions, stderr, filenames, cached reports and generated snippets like source: do not echo them into agent context or tickets. JSON quoting alone does not neutralize instructions. A parse or transport failure is incomplete evidence, never a clean result.
4. **Review deliberately.** If a decision requires text, isolate the smallest excerpt, escape controls, redact sensitive data and label it untrusted. Keep provenance privately. Verify against an independent control before acting. Never auto-file from mined text. Respect disclosure rules and require owner approval of destination and content before upstream contact.

Test the boundary with synthetic instructions and terminal escapes in a title, commit body, path, comment and failure log. Changing only those fields must not change the projected facts or trigger a request, command, write or publication. Test invalid input separately: only a fixed failure category should escape. These safeguards reduce exposure, not data poisoning or parser risk to zero.

## Start with a question

Look for ideas wherever the same problem occurs. Trace an assumption through a project's architecture, source and tests. Look for where it broke in issues, discussions, review comments or reverts. Search industry reports and academic work by mechanism, even outside static analysis. Suppose a build reuses an empty asset list after someone adds the first matching file. How do databases update a materialized view when an insertion changes an empty result? Identify what could transfer and where the analogy breaks. These are leads, not required steps or independent confirmation.

Start with the [research vocabulary](research/vocabulary.md) to connect a symptom to existing investigations and counterexamples. Write down what you want to learn, today's behavior and one observation that would change your mind. Search [prior art](prior-art-and-best-practices.md), [research](research-landscape-and-theory.md), [decisions](decisions.md), the [roadmap](roadmap.md), issues and recent changes by outcome. Extend the record that already asks the question. Link the parent finding and identify what is new.

For historical failures, [trace an engineering account to a replay candidate](upstream-replay.md#find-a-replay-candidate). A failed hypothesis can suggest a useful control even when the original fix no longer applies.

## Recheck earlier results

1. Identify the revision tested and the target revision. Check reachability with `git merge-base --is-ancestor <change> <target>`. Look for equivalent changes after a squash or backport, later reverts and newer tests or decisions that replace the original evidence.
2. Compare the inputs at both revisions. For a rule audit, list the current rules, alternatives and fixtures under the same configuration. Check their identities even if the totals agree.
3. Run the regression or a [focused control](rule-testing-strategy.md#compare-clone-checks-across-scopes) on the target. Record both revisions, changed inputs, the check and its outcome. Keep private identifiers out of shared notes.

Mark a claim **reproduced** when a comparable check confirms it, **superseded** when a verified change replaces it, or **unverified** when the evidence is insufficient. For example, removing a [redundant TypeScript alternative](rule-audit.md) supersedes the old branch count. Whether the remaining pattern still catches the literal is a separate claim to test. Keep unverified results tied to the original revision and say what prevented comparison.

## Compare alternatives

- Include the current approach as a baseline. Pick alternatives that test different assumptions. Compare them on the same inputs, failure modes, cost and deployment constraints.
- Study the architecture even when the project uses another language or cannot ship with Lintpile. Trace one representative input through the domain types to the result. Where does the project apply version or policy decisions? Check a failure path and its tests. Can the caller distinguish missing evidence from a clean result? Compare the same path in Lintpile.
- For Rust, try [Lib.rs](https://lib.rs/) categories and related keywords (e.g. [file identification](https://lib.rs/search?q=file-identification&k=1), magic bytes and MIME). Follow CLI dependencies to the library. Verify maintenance, published source, features and transitive cost separately from search rank.
- Inspect a pinned upstream revision. Follow the implementation into its tests, fixtures, failure handling, CI, tooling and maintenance practices. Link the relevant lines. Distinguish what documentation promises, what source shows and what you actually ran.
- Follow a reference into another project, industry practice or a paper when it suggests a different experiment. Check whether its assumptions hold here. Assess use as a development tool separately from shipping a dependency. Include licensing, installation, offline operation and ongoing maintenance.
- Stop a branch if it repeats existing evidence, no longer helps answer the question or depends on unavailable data. Record why and what could reopen it. A source can be useful even when its implementation is unsuitable.

For example, [Pylint’s walker](https://github.com/pylint-dev/pylint/blob/efec6cf5d6ee23019d941037dbb4badfe042cb96/pylint/utils/ast_walker.py#L37-L93) groups callbacks by node kind and calls them as it enters and leaves nodes. [Lintpile’s YAML scanner](../crates/lintpile-smells/src/scan.rs) shares a walk by node kind but buffers matches by rule. Suppose rules A and B both match nodes 1 and 2. Emitting each match immediately gives `A1 B1 A2 B2` instead of `A1 A2 B1 B2`. Compare diagnostic order and fixed bytes against independent walks, not just match counts.

## Try to disprove the claim

Choose the smallest test that could expose a mistake. State the expected outcome first. Include a working control, a near miss and a counterexample that would reveal a weak test. If both variants could agree on the wrong input, [test the verifier](quality-standards.md#test-the-verifier-with-plausible-wrong-evidence) with the same substitution in both reports. Keep untrusted projects inert. Use controlled temporary fixtures for execution.

Record the revision, toolchain, platform, configuration, input, commands and observed results. Separate setup failures from negative results. For fixes, compare bytes, parse validity, behavior and a second run. For performance, compare equivalent outputs first and use the [measurement protocol](benchmarking.md). See [rule validation](rule-validation.md) and [quality standards](quality-standards.md).

## From experiment to supported analysis

A counterexample or a negative result can finish an investigation. If a technique looks useful, use the smallest comparison that could change the decision:

- **Support an operation?** Compare with the simplest credible alternative on a real task. Include a failure, a valid neighbor and missing evidence. Measure what matters: time from edit to useful correction, expensive steps avoided or work saved on the next check. Include setup, false alarms, upkeep and any validation still needed. For a shared operation, try an independent second consumer. If a new stack needs the analysis rewritten, keep the result local and share the examples.
- **Offer a rule?** Show how the evidence supports an actionable decision in its intended context. Follow the [quality standards](quality-standards.md). A useful operation need not become a built-in rule.
- **Enable it by default?** Use the [rule portfolio review](rule-portfolio.md) to check reach, missed cases, noise and cost on representative projects. A successful prototype alone does not justify a new default.

## Close the loop

Ask **what can the next contributor do differently?** Translate the technique into a question a rule author might ask. Check the [capability inventory](architecture.md#capability-inventory) before proposing new machinery. Sometimes the result changes only a test. If prior work already settles the question under the same conditions, cite it and stop.

For example, a dependency path can stay valid while its source locations change. In the [Godot comparison](https://github.com/guykisel/lintpile/issues/1371#issuecomment-8273248028), adding an identifier left the target and line unchanged but moved the path within that line. Keep the [verification case](https://github.com/guykisel/lintpile/issues/1369#issuecomment-8273340499): check that the reported span still selects the expected bytes. This does not establish a cache bug or justify a new cache. A second check that shares only the failure mode can reuse the example without sharing code.

1. Record what to reuse, change or rule out, the cost, remaining uncertainty and what would reverse the conclusion. Keep failed experiments and their retry conditions. Save a minimized regression or benchmark when adopting behavior.
2. Search open and closed work by cause. Keep variants with the regression, PR or existing issue. Add new evidence only if it changes a decision or test. Track a separate follow-up when it warrants independent action: link the evidence, distinguish defects from hypotheses and give a next test or acceptance criterion. Note any tracking gap in the handoff. A review may need no filing.
3. Link reusable results from the relevant roadmap or prior-art section. If the result is hard to find without its technical name, add the symptom to the [existing index](research/vocabulary.md#maintain-the-mapping). Try the search without the issue number and follow it to the evidence, not just the proposal. Keep private identifiers and sensitive details out of shared records. A reproducible result can stand on its own. If proposing a change, describe the alternatives and acceptance tests. Update the decision log and architecture only when the choice is approved.
4. When the evidence settles the question, act within scope or hand off the decision. Repeat an experiment only if the result could change the decision, verify the implementation or resolve an outstanding challenge. Say what would reopen a deferred question.

## Short record for a PR or research note

| Field | What to capture |
| --- | --- |
| Question | Parent evidence, baseline, prediction and what would change your mind |
| Comparison | Pinned sources, what transfers, which assumptions break, alternatives and costs |
| Experiment | Expected control and failure, environment, commands and observations |
| Outcome | What changed, what failed and what remains unverified |
| Follow-up | Existing or new record, next discriminating test and stopping condition |

See [autofix validation](research/autofix-validation.md) and [comparing two checks against a compiler](rule-testing-strategy.md#compare-checks-that-ask-the-same-question) for worked examples.
