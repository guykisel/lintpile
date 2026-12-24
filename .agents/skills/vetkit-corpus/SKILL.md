---
name: vetkit-corpus
description: Use for vetkit corpus regressions, performance measurements, snapshots and diagnostic comparisons.
---

1. Follow docs/benchmarking.md. Record revision, toolchain, manifest pins and selected targets. Run mise run corpus for local smoke checks. Treat skipped Lyra as missing evidence.
2. For a comparison use the same pinned ripgrep target and release profile on both revisions. Store snapshots outside scanned roots and preserve the baseline. Compare new and resolved findings separately even if counts match. Report elapsed time, convergence, parser failures and unavailable metrics. Use trace-summary for slow spans and repeat timings before attributing a regression.
