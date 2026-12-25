# Evaluate a pinned Git checkout

Use `mise run evaluate-corpus` for a local, read-only comparison of trusted Lintpile binaries on the same full checkout. Unlike [corpus snapshots](benchmarking.md), this checks complete diagnostic records, not just counts. It never fetches projects or runs their builds. Use Python 3.11+, Git and a **clean, standalone** Git sample with a full commit ID. Keep samples and reports outside the Lintpile tree. Review the checkout and its local Git configuration before use.

For example, with the [pinned ripgrep checkout](../corpus/manifest.toml) already installed:

```powershell
mise exec -- cargo build --release --locked -p lintpile-cli
$sample = Join-Path $HOME '.lintpile-corpus/ripgrep'
$out = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString())
mise run evaluate-corpus -- $sample 4649aa9700619f94cf9c66876e9549d83420e16c $out --binary target/release/lintpile.exe
Get-Content "$out/evaluation.md"
```

Use `target/release/lintpile` on Unix. Add `--base PATH` for a previously built release binary, with a **new** output directory. Record both source revisions, toolchain and build flags alongside the reports. Binary SHA-256 digests identify the actual programs. Use comparable feature sets and the same host. The runner rejects project or ancestor `lintpile.toml` files and clears `LINTPILE_*` overrides; it exercises defaults and automatic target detection. Git ignore settings still apply. `--timeout` bounds each CLI process in seconds (default 600). No changes to global settings or persistent caches are needed.

## Read the evidence

- Start with `evaluation.md` and `evaluation.json`. Check context, selection, source coverage and cache consistency **before** interpreting differences. A consistent run can still have unavailable sources. Each binary runs `check --shadow --format json` uncached, with a fresh cache, then warm. Wall time includes process startup and report output. These are single observations in fixed order, not performance estimates. See [timing guidance](benchmarking.md#time-a-full-scan) for repeated measurements.
- Under `candidate/` and optional `base/`, `inventory.json` compares Git paths to the fill run's schema-2 cache keys and text states. Check `unselected` against `git_ignored`; use `git check-ignore -v --no-index -- PATH` for the matching pattern. Other omissions may be default directory exclusions, submodules or unsupported inputs. This is **not** a parser or per-rule execution log. Uncached selection is checked by counts and coverage, not a separate path list.
- Each `MODE.json` contains the original report. `MODE.ids.json` lists full-record digests in diagnostic array order. Look up each added ID in the new array and each removed ID in the old one, including multiplicities. `delta` compares uncached base to uncached candidate, or uncached to the named cache mode within a binary. Changes to messages, spans, severity or edits count as removal plus addition, not necessarily new defects.
- `review.json` contains up to `--per-rule` sites per observed rule (default three), one per file, selected deterministically by lowest full-record digest per file then per rule. `index` points into `uncached.json` (zero-based). Keep separate reviewer copies. Inspect surrounding source and record `label` as actionable, intentional, false alarm or uncertain. Preserve disagreements. This is a triage sample, **not** an estimate of precision. Look for missed sites independently. Reports can contain private paths, source and suggested edits; keep them local.

Exit 0 means consistency checks passed, **not** zero findings or unchanged behavior. Exit 1 flags cache parity, inventory integrity or cross-binary context/selection/coverage differences. Ordinary diagnostic changes between binaries are reported for review, not automatically rejected. Exit 2 indicates setup or execution failure; discard incomplete results. Save a failing case before rerunning in a fresh directory.
