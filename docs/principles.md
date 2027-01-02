# Lintpile project principles

**Help people discover in seconds what they would otherwise discover in minutes, hours or days.** Give the person making a change enough evidence to take the next step while the change is still fresh. A level designer needs the broken asset reference before cooking the game just as a programmer needs the failing call before CI. Judge speed by the time to a useful correction, including time spent investigating false alarms.

For example, if a build script names a missing input, show the reference and the path it resolves to before the build starts. If an earlier step might generate that file, check the dependency or explain what remains unknown. A fast local check should make clear which work still needs CI.

Use these principles to choose work, design features and review changes. They describe the direction of the project. For current behavior see the [architecture](architecture.md). For evidence required to claim support see the [product requirements](requirements-review.md).

## Build an analysis platform for rule authors

**For inputs and facts Lintpile already supports, adding a check should mostly mean writing the rule and its examples.** Give each rule a clear interface. Declare its identity and defaults once, say when it applies and what evidence it needs, then describe the finding and any proposed fix. A contributor should be able to test that decision without running the CLI.

For example, a file can exceed a size budget even when it's too large to read. The size rule needs metadata. An encoding rule needs bytes. Report the size violation and say which check couldn't run. Neither author should have to choose a Git snapshot, manage a cache or teach the baseline writer about a file format.

Treat the rule as the unit of authorship and testing. Let a pack run many rules over one parse or use many files to answer one question. Share compatible evidence without making rules depend on each other. In review, ask **which decision did this rule add, and which decisions did its author have to repeat?** Try the [authoring path](roadmap.md#make-the-next-rule-easier-to-write) on a different pack before making it the default.

## Use Lintpile as a research platform

Explore new static analysis techniques even before you know which rule might use them. Start with a failure, a question about how a program works or an idea borrowed from another field. A counterexample, a smaller test case or a result that rules out an approach can answer the [research question](research-workflow.md#start-with-a-question).

For example, a line can contain both `LoadObject<UTexture>(nullptr, TEXT("/Engine/A"))` and `Log("/Game/A")`. Which path is the loader argument? The [experiment](rule-testing-strategy.md#does-the-rule-belong-in-yaml-or-rust) compares a YAML pattern with the native check. Both correctly ignore the logged path. The pattern is useful as a comparison without becoming a second built-in rule.

Keep exploratory tools and their dependencies out of ordinary scans. Use the [experiment results](research-workflow.md#from-experiment-to-supported-analysis) to decide whether to support a technique, offer a rule or enable it by default. Each decision needs its own evidence.

## Choose where to enforce a requirement

First ask whether a type, schema or [single source of truth](#eliminate-recurring-work) can prevent the mistake. When either a rule or a test could reliably catch it, **prefer a static check for a property the available inputs establish**. It can point to the offending change even in code a test never executes. Start with the compiler, existing diagnostics and project configuration before adding a rule.

A test that walks the repository looking for forbidden dependencies is a candidate for [static enforcement](rule-testing-strategy.md#should-this-test-be-a-rule). Keep tests for behavior the inputs don't establish, such as whether a packaged game loads an asset. If proving the claim would require guessing runtime state, narrow the rule or test the behavior directly. Test the rule itself, including what happens when an input is unavailable.

## Learn from prior work

Before relying on a past result, [recheck it against the target revision](research-workflow.md#recheck-earlier-results). Changes to the inputs can invalidate a comparison even when the implementation is unchanged.

For any meaningful change, including configuration, diagnostics and infrastructure, look for comparable tools, packages and standards when practical. Try the closest alternatives on the same representative task. Compare results, setup effort, failure behavior and cost. For example, [actionlint](https://github.com/rhysd/actionlint) integrates ShellCheck for shell scripts embedded in workflows. Consider whether Lintpile can supply the project context and reuse a specialist analyzer.

Prefer an existing implementation when it preserves the distinctions the check needs. Compare the cost of adapting, shipping and updating it with maintaining the smallest correct alternative. Check [licensing and dependency risks](quality-standards.md#supply-chain-review), portability and offline use. For example, a resolver that reads only the working tree can't answer a question about a different staged manifest. You can still reuse a TOML parser and keep [snapshot-specific resolution](rule-testing-strategy.md#should-this-test-be-a-rule) in the project.

Keep the evidence proportional to the decision. A short PR note can link the sources, describe what you tried and explain the choice. Save a reproducible test or benchmark for behavior the project will rely on. If comparison is impractical, say what remains unverified.

## Prioritize gaps in coverage

Start with a failure someone can act on. Compare the closest existing tools against a failing example and a similar valid one. Describe what a Lintpile user would learn that they cannot readily learn today.

Expand language, domain-specific language (DSL) and domain coverage gradually. Start with a real project and a task someone needs to complete. Reduce the case to a shareable fixture, then check representative projects for missed failures, false positives and the effort needed to act on a finding. Use that evidence to decide where broader support is worthwhile.

A reproducible gap is not necessarily the [next priority](roadmap.md#which-change-to-pick-next). Weigh likely harm, evidence of reach and the cost of leaving it open against the work it would displace. A rare unsafe edit can matter more than a frequent inconvenience. Group variants when the same correction and proof cover them.

Give priority to missed failures and to proven checks that can reach an underserved stack or domain when the alternatives offer similar benefit. A check for a missing build artifact might transfer from one CI system to another. Reuse the rule's intent and verify how the second system actually passes artifacts between jobs.

**The same finding can have different value.** If a saved scene names a missing asset, a designer might be able to fix the reference before waiting for a cook. A shared lookup can let rules for several languages resolve references without each author building a resolver. Reimplement a technique when the earlier feedback or work saved justifies maintaining it. Judge a novel technique by the same practical benefits when proposing it for use.

In a [rule review](rule-audit.md#review-a-proposed-rule), look for gaps **between tools** rather than gaps in a catalog. An asset registry can identify a texture and a build report can list the packaged files. A developer or agent still needs to know whether a level requires a texture missing from that target's package. Reuse the observations, match their identities, revision and target, and check that the inventory covers the package before claiming an omission. If the build already answers the question in time, point to that check instead of maintaining another one.

## Prefer broadly useful foundations

When two changes address comparable needs, prefer the one that also unlocks other kinds of analysis. Ask which independent problems it helps solve and what contributors could combine with existing capabilities. A shared operation that helps Lintpile check its own code and helps a game team catch a failure is a strong candidate. Urgent correctness and data loss risks come first.

When a failure exposes a recurring question, look for another check that already answers it. A load during Tick and a mutation inside an assertion both depend on **when an expression runs**. Compare the answers on the same small examples before sharing code. Keep the consequences and advice specific to each rule.

Start with a real failure. A useful first step can be a local fix and a counterexample another contributor can reuse. Don't delay the fix to design a general interface. If the two checks need different facts, share the examples and keep the implementations separate.

Before claiming broader support, try an application that didn't shape the design. Identify what worked unchanged, what needed an adapter and what the evidence couldn't establish. Until then, describe further uses as candidates.

## Accelerate Lintpile's own development

When choosing between worthwhile issues, favor work that helps contributors deliver and verify many future changes. Run Lintpile on its own code, configuration, documentation and build scripts. Look for repeated manual steps and mistakes that reach review despite passing tests.

Judge the benefit by the time from reproducing a failure to verifying the correction. On the next independent change, compare with the simplest previous approach. Separate setup from recurring effort. Show which step a contributor could skip or which mistake they caught earlier without losing coverage. For example, showing which findings changed on a pinned project can save more review time than a faster scan that still leaves contributors comparing reports by hand.

Pair tooling improvements with real checks. A clean run on Lintpile tells us little about an Unreal rule if the repository never exercises it. Try the same workflow on a representative game project and use the results to improve the rule.

## Make the next check easier to build

Before adding new logic, look for reusable pieces in the code, tests and tooling. Ask what the next contributor could **compose instead of rediscovering**. A single caller can justify a private helper if it isolates a tricky decision, makes an invariant explicit or lets us verify the answer independently.

Judge the result by what the next change requires someone to know, implement and test, not by lines removed. Repeated fixes, complex branches and similar code are clues, not quotas. Prefer a small local function or type over a new public interface. If abstraction would hide important differences, share examples instead. When you extract something useful, make it [easy to find and test](architecture.md#compose-and-test-a-local-fact). Record worthwhile work outside the current scope for follow-up rather than expanding every patch.

Turn useful research into tools other contributors can use. Before implementing an algorithm, check [existing capabilities](architecture.md#capability-inventory) and maintained libraries against the task and its counterexamples. Reuse a good implementation. If the gap is specific to Lintpile, isolate that part and document its limits. For example, a library can measure string distance, but only the caller knows which names are valid for this target.

Keep rule crates independent. Don't add a dependency from one rule crate to another. If several packs need the same analysis, promote the tested primitive to a focused, rule-free utility module or crate. Keep the dependency one-way and keep pack-specific reporting and policy in each caller. See the [current boundaries](architecture.md#boundaries).

Test the [self-check itself](roadmap.md#make-the-next-rule-easier-to-verify). In a disposable copy, introduce a known mistake where the policy should apply and keep a valid neighbor. Then weaken the detector or narrow its scope. Which test fails? Set expectations independently of the policy under test; a clean checkout alone cannot show that the protection still works. A compiler or engine can help establish the expected answer during development without becoming a prerequisite for a local scan. See the [worked comparison](rule-testing-strategy.md#compare-checks-that-ask-the-same-question).

## Eliminate recurring work

Before adding a check for drift, ask whether both sources need to exist. If a rule registry and its documentation must list the same IDs, consider [generating the catalog](site/build.py) from the registry instead of maintaining a second list and a checker. If the documentation deliberately covers only a subset, check that its references resolve rather than demanding identical lists.

Look for repeated vocabulary as well as repeated code. If several places branch on the same closed set of strings, consider parsing once into an existing enum or defining a local one. Use a constant for a single shared spelling. Keep open-ended project names as data and preserve the distinction between unknown values and missing input.

Look for magic numbers, repeated patterns and other literals. Name a meaningful limit even if used once, give its units and explain why it applies. Share a value when its uses should change together: the [Tick matcher](../crates/lintpile-syntax/src/utilities/unreal-tick-site.yaml.inc) uses one name pattern for qualified and unqualified callbacks. Equal values alone aren't enough. The clone scanner's byte limit and the Unreal asset header budget can change independently.

## Keep project context composable

A repository can contain several projects with different policies. Resolve context at the scope where it applies. Let explicit settings override discovery, explain which evidence selected a value and report ambiguity. Keep these dimensions independent.

| Dimension | Design question |
| --- | --- |
| Version control | Which bytes are being checked, from a Git index, a Perforce shelf, a Lore workspace or an export without VCS metadata? |
| Operating system | Where does analysis run and where will the product run? |
| Filesystem | What case, path, link and naming rules apply at the source and destination? |
| Language | Which grammar and language version apply to this file? |
| Game engine | Which project owns the file, and does it use Unreal, Unity, another engine or none? |
| Technology stack | Which frameworks, build tools, SDKs and versions determine behavior? |
| Focus area | Is the team assessing correctness, performance, portability or another concern? |

For example, a Linux worker can check a Windows package for case collisions. The destination determines which names collide. The worker's filesystem determines which files it can read. Test both assumptions independently.

## Organize rules by purpose

Group rule sources, fixtures and documentation by the problem or domain they serve. Let users find and configure Unreal checks together and review performance across engines. Keep language, applicability and focus area visible. A change from YAML to Rust should preserve rule identity, configuration, suppressions and baselines.

Keep product-specific behavior in adapters. Share policy across them when the underlying contract matches. Model relationships across source, assets, configuration, builds and delivery. If a texture disappears, an unchanged level referencing it can become invalid. Report both locations and include the dependency when deciding what to recheck.

## Make results trustworthy

- Across engines, prefer a maintained format reader that meets the rule's version, resource and diagnostic needs. Default to `binrw` for custom byte-aligned records and bounded binary headers. Choose a specialist when the layout or input requires it. Justify handwritten parsing with a concrete gap or measurements. See [choosing a binary reader](quality-standards.md#choosing-a-binary-reader).
- Separate findings, coverage and enforcement. Show skipped inputs and unavailable capabilities even when policy passes.
- Distinguish an observed change from a possible consequence. Moving a comparison ahead of a relevancy check can make it run for more actor–connection pairs. Show which pairs now reach it and why. An agent can inspect the callers for another guard without a load test. Leave the actual server cost open unless measured.
- Before calling a missing finding a fix, verify that the rule ran with comparable inputs, dependencies and policy. Check whether a suppression or baseline hid the result. If you cannot establish why it disappeared, record it as unresolved. See the [scoped clone example](rule-testing-strategy.md#compare-clone-checks-across-scopes).
- Identify the snapshot, relevant configuration, versions and target so someone can reproduce a result. Disclose when settings and analyzed files come from different snapshots.
- Explain the evidence, impact and remedy to people. Give editors, agents and CI stable identifiers and versioned structured output. Plan migrations for incompatible changes.
- Keep ordinary checks local, offline and read-only. Require explicit intent for writes, executable extensions and data export. Validate fixes against behavior and repeated application. See the [quality standards](quality-standards.md).

## Support gradual adoption at scale

Make the first useful check easy to run with little or no configuration. Choose defaults that surface high-confidence, actionable problems. Group repeated reports, keep opinionated checks opt-in and make exceptions easy to scope. Show which settings took effect and how to correct a mistake.

Design for a coding agent to resolve routine findings during an edit, before a build or human review. Use structured output and predictable exit codes so the agent can investigate, revise and recheck without parsing prose. Involve a person when the next step needs permission or a decision about intended behavior. Test the same task with and without an agent.

Let teams start with a single check, vendor selected packs, add private rules and ratchet policy against a baseline. Keep optional integrations optional for standalone and disconnected use.

Measure time to the first actionable result and total time on representative projects. Include cold starts, repeated edits, full scans, memory and I/O. Compare with the existing workflow, including any CI wait the check can avoid. Track regressions and test recovery from missing tools, interrupted runs and stale caches. Bound resource use and make incomplete work visible. Compare incremental, cached and parallel results with a full scan of equivalent inputs under the same reporting scope.

For agent workflows, measure time from edit to verified resolution. Count human interventions, unresolved findings and incorrect resolutions separately. Check that the requested behavior still works, even when the quickest way to silence a finding would be to undo the change.

## Review a change

When a recommendation establishes a reusable practice, update these principles or the relevant contributor guide in the same change without waiting for a separate documentation request. Explain when the practice applies and why. If Lintpile can detect violations reliably, add a focused rule with positive and negative examples.

For a product change, identify the user benefit, the assumptions the change depends on and a realistic case where those assumptions differ. Test the combinations that could change the result. Document unsupported cases and record lasting trade-offs in [engineering decisions](decisions.md).
