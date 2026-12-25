---
name: lintpile-rule-validation
description: Challenge Lintpile rules with adversarial fixtures, lookalikes, false positives, missed findings and regression tests. Use for independent validation or a rule quality audit. Pair with lintpile-autofix-review for edits.
---

Choose an [independent reference](../../../docs/rule-validation.md#independent-validation-sources) and isolate the [failure mechanism](../../../docs/rule-validation.md#why-a-rule-can-be-wrong) before labeling a mismatch.

Read the [rule validation guide](../../../docs/rule-validation.md) and inspect the real rule, trigger prefilter, target gates and parser selection. Define the behavior and expected evidence before looking at observed results.

- Pair each positive with a near miss that changes one semantic fact. Try both syntax-preserving variations and scope changes. Include expected absences. For a suspected miss, establish that the rule ran on that input.
- When [two checks need the same fact](../../../docs/rule-testing-strategy.md#compare-checks-that-ask-the-same-question), compare them on shared examples. Independently test an agreement as well as disagreements.
- Verify the exact rule ID, count, location, confidence and emitted fix where relevant. Replay in the CLI when routing, suppressions or caching could explain the result. Compare changed and staged scopes only on equivalent bytes and dependencies.
- Choose the smallest technique that tests the uncertain assumption. Use generated examples for many equivalent inputs, mutation testing for weak Rust assertions, and the lintpile-corpus skill for prevalence and manual review. Use lintpile-autofix-review for every proposed edit.
- Minimize counterexamples. When changing rules, retain permanent positive and negative fixtures using lintpile-rule-author. For review-only work report unresolved gaps with reproductions. State which cases passed, failed or were skipped, and avoid claiming accuracy from unlabeled findings.
