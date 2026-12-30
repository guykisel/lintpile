---
name: lintpile-experiment
description: Design and run a controlled Lintpile experiment to test a hypothesis, compare implementations or reproduce a disputed behavior. Use lintpile-research for upstream surveys and lintpile-corpus for routine dataset runs.
---

State the question, one prediction and what outcome would challenge it. Pick the smallest useful fixture, a baseline and a counterexample. Change one factor at a time and verify it changed. Use a temporary workspace for synthetic inputs and isolate caches, outputs and Git configuration from the real checkout. Keep sample code inert.

Record the checkout revision and dirty state, tool versions, fixture bytes or generator, relevant configuration, command, exit status and observable result. For correctness compare actual findings and bytes against an independently specified expectation. For performance first show equivalent output and follow [the corpus protocol](../../../docs/benchmarking.md) for warmups, cache states, repetitions and reporting.

Investigate unexpected results. Reduce failures to a small regression case and record unresolved issues. Distinguish a reproduced result from a hypothesis and name the largest remaining uncertainty. Keep the evidence that would let another developer repeat the test. If proposing adoption, [separate support for the analysis from rule defaults](../../../docs/research-workflow.md#from-experiment-to-supported-analysis). Avoid automatic commits or overwriting existing baselines.

Examples include [cache invalidation](../../../docs/incremental-analysis.md) and [Git index versus working files](../../../docs/vcs-inputs.md).
