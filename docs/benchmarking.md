# Corpus and performance measurements

`mise run corpus` scans Vetkit and optionally an existing Lyra checkout selected by `VETKIT_LYRA_DIR`. An unavailable optional target is skipped. The [manifest](../corpus/manifest.toml) pins ripgrep. Selecting it fetches source into the configured corpus cache. Keep snapshots and traces outside analyzed roots.

## Reproducible comparison

Run these PowerShell commands from the same checkout and keep the baseline across revisions.

```powershell
$baseline = Join-Path ([IO.Path]::GetTempPath()) "vetkit-before.json"
mise exec -- cargo run --release --locked -p vetkit-cli -- corpus --only ripgrep --snapshot $baseline
mise exec -- cargo run --release --locked -p vetkit-cli -- corpus --only ripgrep --compare $baseline
```

The runner performs a dry-run fix pass. Snapshots include counts by rule and severity, elapsed time and convergence. Comparison prints the total diagnostic delta. Review individual findings separately. A flat total can conceal both additions and removals.

## Time a full scan

```powershell
$trace = Join-Path ([IO.Path]::GetTempPath()) "vetkit-trace.json"
mise exec -- cargo run --release --locked -p vetkit-cli -- --trace-perf $trace check --no-cache --stats
mise exec -- cargo run --release --locked -p vetkit-cli -- trace-summary $trace --format json
```

Use untraced release builds for timing. Record compiler, revision, corpus hash, OS, processor, worker count, exclusions, file counts and effective configuration. Compare uncached, primed and one-file-change scans separately. Run at least 20 repetitions for a p95 and report median and p95 wall time. Include peak memory and verify the same diagnostic fingerprints for identical inputs.

Linter times sum work across threads and can exceed elapsed time. File timing comes from `check --stats`. The trace summary groups spans by name. Cached scans still read content for hashing. No latency budget has been established.
