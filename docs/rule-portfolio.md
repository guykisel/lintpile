# Which rules should Lintpile maintain?

Review the defect, the implementation and the deployment separately. A sound rule can be redundant for a team already running another analyzer. A valuable check can have a brittle implementation. Distinguish the decision to repair a matcher from the decision to remove it.

See [testing and choosing a rule implementation](rule-testing-strategy.md) for measured mutation survivors, a YAML versus Rust trial and a rule cost experiment.

## Local audit

On the dirty Windows worktree at cd985d9, I used the debug CLI with VCS disabled, Unreal target 5.5, embedded rules and `check --no-cache --format agent`. Inputs were isolated temporary files. No project rules were edited. These are selected syntax probes. They do not establish defect rates or runtime type identity.

**Reachability.** I copied the ten non-golden fixtures under rules into a temporary project, retaining their relative paths. I blanked lines containing ruleid, ok and lintpile-target directives, then enabled the Unreal target in the project configuration. Every one of the 26 YAML IDs appeared in findings. The check exited 1. This establishes a reachable match for each rule in that configuration. It says nothing about individual alternatives, production activation or whether the warning is justified.

**Counterexamples.** A second run used 33 one-file examples plus the configuration. It exited 1 with two errors, sixteen warnings and two hints. All twenty findings were at line one with high confidence and no fix. Each row below includes the positive and control cases.

| Rule family | Observed behavior | Decision |
|---|---|---|
| [Unreal tick loads](../crates/lintpile-unreal/src/cpp/patterns/unreal-cpp.yaml) | StaticLoadObject matched in Tick and stayed quiet in BeginPlay(float dt). Renaming just that parameter to Tick caused a match. A queued lambda inside Tick also matched | Repair. Bind the function name precisely. Distinguish lexical nesting from execution on the tick path |
| Unreal header namespaces | Both a global using namespace std and one inside an inline function in a .hpp were errors. A using declaration was quiet | Restrict the global pollution claim to escaping directives. Offer an explicit local ban separately if requested |
| Self-comparison in tests | In Python, C++, C#, Rust and TypeScript the same variable matched and distinct names stayed quiet. Repeated iterator or function calls also matched in all except the Rust probe. Rust assert_ne with the same name matched too | Share adversarial cases across languages. Separate a constant success, a likely failure and two evaluations that may differ. Do not assume identical semantics or fixes |
| [Python dictionary access](../crates/lintpile-smells/src/patterns/python-smells.yaml) | A membership guard followed by a read or an assignment to the same key matched. A different key stayed quiet | Exclude writes from lookup advice. Preserve a present None value |
| [Bash tracing](../crates/lintpile-smells/src/patterns/bash-smells.yaml) | set -x matched. Combined -ex, -o xtrace and the disabling +x stayed quiet | Now recognizes [trace requests](https://www.gnu.org/software/bash/manual/html_node/The-Set-Builtin.html) in the first short-option cluster (`-ex`, `-xe`, `-euxo pipefail`) or leading `-o xtrace`. Does not infer final state, later option groups or [guard intent](https://github.com/guykisel/lintpile/issues/113) |
| [Lua placeholder](../crates/lintpile-smells/src/patterns/lua-smells.yaml) | error("TODO") and error("Todos missing") matched. error("Bad file") stayed quiet | Now requires a whole marker in a string literal. `Todos missing`, `Todos los archivos` and a variable named `todo` stay quiet. A whole word can still be domain text |

**Complexity experiment.** In a disposable override of [the TypeScript rules](../crates/lintpile-smells/src/patterns/ts-smells.yaml), deleting the specific expect(true).toBe(true) alternative preserved the entire findings array. Test pairs were true/true, x/x, x/y, next()/next() with toBe, and true/true with toEqual. Only x/y was quiet. The general repeated-expression pattern already matched the literal example. Both runs exited 0. A separate C# control set in those runs confirmed that a ContainsKey guard followed by an indexer assignment also receives the double-lookup hint. A same-key read matched and a different-key read stayed quiet.

## What to automate

1. **Prove simple contradictions first.** Detect a predicate and its exact negation on the same node in an all group, or an exhaustive predicate and its negation in any. Require identical binding and scope semantics. A universal subexpression does not make the containing rule universal. Reject only proven defects and preserve intentionally broad policy checks.
2. **Require a witness on each side.** A defect example must produce the intended finding. A nearby valid example must stay quiet while the rule is active. Record language, target, path, parser and trigger eligibility. A disabled rule cannot establish a valid negative.
3. **Challenge each branch.** Remove an alternative, relax a guard or bypass a literal prefilter in a temporary copy. Compare exact diagnostics and edits. An unchanged result can mean redundant logic or missing test coverage. Report which branch lacks a distinguishing case. Review deep descendant searches, broad negations and many exceptions before relying on raw line counts.
4. **Test portability of the idea.** Define one behavioral claim and counterexamples for the family, then keep language-specific semantics in each matcher. A debug statement and a shadowed function call require different evidence. Document why a sibling is useful or omitted. Do not demand one implementation per language.

## When to delegate or retire

| Candidate | Existing check to compare | Evidence that could justify Lintpile coverage |
|---|---|---|
| Python breakpoint | [Ruff T100](https://docs.astral.sh/ruff/rules/debugger/) | Vendored Python environments without Ruff or ship-only path policy |
| TypeScript debugger | [ESLint no-debugger](https://eslint.org/docs/latest/rules/no-debugger) | A no-install preflight for teams without configured TypeScript parsing |
| C# dictionary lookup | [.NET CA1854](https://learn.microsoft.com/en-us/dotnet/fundamentals/code-analysis/quality-rules/ca1854) | Early feedback where semantic build analysis is unavailable. Prefer the compiler-aware result where it covers the same case |
| Header namespace pollution | [clang-tidy global names in headers](https://clang.llvm.org/extra/clang-tidy/checks/google/global-names-in-headers.html) | An Unreal-specific build policy or coverage before generating a compilation database |

These are documented overlaps. Compare actual tool versions, enabled rules, paths, latency and diagnostics on the same revision before switching defaults. Avoid double reporting. Keep a useful standalone fallback opt-in when the native linter consistently provides the better answer.

Track opportunities to fire, reviewed unique catches, false alarms, duplicate reports, elapsed cost, severity and time saved before a later gate. Count distinct regressions across changes, not repeated CI runs. Zero findings with zero eligible sites gives no evidence. Retain rare high-impact checks with a credible failure and a regression fixture. Consider retirement after representative exposure, failed attempts to demonstrate unique benefit and a cheaper replacement. Preserve migration guidance for rule IDs, overrides, suppressions and baselines. Use human review for these decisions.

## Review a deployed rule

Start with a decision that could change: keep, repair, narrow, delegate or retire. Review after a meaningful change in exposure, platform support, competing tooling or repeated user reports. A rare failure with high impact can justify keeping a cheap guard. A popular warning can still waste time.

1. **Define the unit.** Choose a distinct defect, eligible call, asset or change. Record the tool version, enabled policy, project and target strata, comparison period and excluded inputs. Repeated builds of one commit are not independent catches.
2. **Review a sample.** Include new, suppressed, unchanged and missing cases, not just edited findings. For consequential defaults have two reviewers independently label correctness (right, wrong, uncertain) and usefulness (actionable now, already covered, not useful, uncertain). Record disagreement before reconciliation. See [labeled review work](https://github.com/guykisel/lintpile/issues/78).
3. **Compare alternatives.** Match reports from the same inputs by underlying defect, not just line. Track unique justified catches, earlier feedback, duplicates, mistakes, known misses, review effort and incremental runtime. Distinguish an installed analyzer from a rule actually enabled at the relevant stage.
4. **Choose and document a reversal condition.** Treat unavailable evidence as unknown. A suppression may mean intentional policy, known debt or a bad match. Do not use suppression rate alone as a quality score.

| Evidence | Decision to try | Check before changing policy |
| --- | --- | --- |
| Justified unique catches or a credible expensive regression | Retain with a named witness | Is the guard still reachable under current targets? |
| Valuable claim, recurring errors concentrated in one syntax or binding | Repair or narrow | Hold out examples and compare lost findings as well as gains |
| Correct but useful only for a particular team or deployment | Move to targeted or advisory policy | Preserve the relevant project's coverage and document activation |
| Existing analyzer catches the same defects more accurately | Delegate in that environment | Compare timing and paths, including standalone and offline users |
| Representative exposure, no demonstrated benefit and a cheaper alternative | Deprecate, then retire after review | Document replacement, exceptions and fallback; test consumer migration |
| No eligible sites or missing inputs | Defer the decision | [Find a different corpus](benchmarking.md#finding-a-corpus) or restore coverage |

For example, replay the [Python debugger cases](rule-transfer.md#python) with the current checks, then sample [pinned projects](benchmarking.md#finding-a-corpus) where those calls occur. Compare the same revision, paths and policy with Ruff T100 enabled. Count an import and its call separately as reports, not as two prevented incidents. Keep a shadowed name as a control. If both catch the same call before submission, prefer one report there. If Ruff catches the same defect later in CI, credit the standalone check with earlier feedback, not a unique catch. Neither result alone decides the default for teams without Ruff.

Bring that distinction to the [next portfolio review](roadmap.md#review-the-portfolio). A missing comparison tool leaves the overlap question open; it does not make every finding unique.

Before removal, inventory policy overrides, suppressions, dashboards, fixtures, downstream rule packs and baseline entries using the old ID. Publish the replacement or explain the loss. Compare full scans under both policies, inspect additions and removals, and preserve the previous configuration for rollback. Never silently reuse an old ID for a different claim or treat removed diagnostics as [debt repaid](ratcheting.md).
