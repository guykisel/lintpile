# Gradually tighten project standards

Start with the whole project and the rules you want new code to meet. A baseline grants a fixed allowance for each existing fingerprint. A second occurrence beyond that allowance goes through the normal severity, confidence and category policy. Fixing an unrelated issue cannot buy room for another fingerprint.

## Adopt and enforce

Run these commands from the project root. Keep the approved baseline in version control. Pass it explicitly in the enforcement job so snapshot creation stays unfiltered. Keep generated reports and snapshots outside the scanned tree, or exclude their paths in both scans. Otherwise adding a baseline file itself changes the inventory.

```sh
lintpile check --shadow --write-baseline ../approved.json
lintpile check --baseline ../approved.json --fail-on warning
```

Run the first command once on the agreed starting revision. Run the second on each proposed change with the approved snapshot from the trusted base revision. Avoid shadow mode in the enforcement job. New warnings must still satisfy configured policy. A full scan includes unchanged dependencies, which matters for graph checks. This workflow also works with a Perforce workspace or an exported file tree.

## Review reductions

Snapshot creation exits 2 without replacing the destination when expected source exceeds the text-read limit, is classified as binary or is not valid UTF-8. See [source coverage](../README.md#source-coverage-and-ci). Other coverage checks below still require review.

After fixes, generate a fresh, **unfiltered** snapshot. Omit both the check flag `--baseline` and the configuration setting `workspace.baseline` for this scan. A filtered report omits existing allowances and would make them look resolved. With either filter active, `--write-baseline` exits 2 without creating or replacing the destination, even in shadow mode or when writing to a different file.

```sh
lintpile check --shadow --write-baseline ../current.json
lintpile baseline-diff ../approved.json ../current.json --format json
```

The comparison is read-only by default. It reports introduced, persistent and unseen occurrence counts per fingerprint. An unseen entry may just be outside the scan. Only after confirming both scans covered the full relevant workspace, engine targets, rules and exclusions, use the following command.

```sh
lintpile baseline-diff ../approved.json ../current.json --complete --write-ratchet ../candidate.json
```

The candidate is a new file. Review it before replacing the approved snapshot. For each fingerprint it retains the smaller of the two counts, dropping zeroes. For example, if two old hits drop to one and another rule fires for the first time, the candidate keeps one old hit and grants no allowance for the new rule. Once adopted, reintroducing the second old hit is visible again.

**Exit codes.** Comparison exits 1 for any introduced occurrence, including advisory ones, even when it successfully writes a candidate. It exits 0 for no additions and 2 for errors such as an existing destination. Use regular check for policy-aware enforcement. CI can also compare the trusted baseline against a proposed baseline to reject allowance increases.

### What `--complete` verifies

A version 3 snapshot records scope and digests, not a list of paths or raw settings. `--complete` requires two full workspace scans with matching effective analysis settings, host and targets, pack keys and rule metadata, include/exclude filters, selected paths and suppression evidence. Explicit paths (even `.`), `--changed`, `--since` and `--staged` are scoped. They can produce snapshots for enforcement or preview, but never authorize a reduction. An incompatible comparison exits 2 before creating a candidate. A successful candidate retains the current scan evidence.

This check is deliberately conservative. An ignored file and a legitimate deletion both remove a path. Even an addition or rename changes the inventory. An edit in a file with suppressed findings could move a suppression between findings, so its bytes also matter. If these checks fail, inspect the read-only comparison and review the changed inputs rather than automatically shrinking the baseline. For a version 1 or 2 baseline, rescan the trusted revision with the same build and policy and review the allowances before adopting version 3. Do not grant new allowances merely to migrate.

**Limits.** Use trusted snapshots. Matching evidence does not authenticate files or prove that both checkouts were complete, every input parsed or a native implementation stayed identical across builds. Confirm those conditions before passing `--complete`. Fingerprints ignore line numbers but incorporate paths and matched context or message. Moves between files may look new. Equal replacements with the same fingerprint and multiplicity are indistinguishable. This workflow gates new occurrences, independent of whether they fall on edited lines.

[ESLint bulk suppressions](https://eslint.org/docs/latest/use/suppressions) are a useful precedent for adopting stricter rules and retiring unused allowances.
