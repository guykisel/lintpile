# Gradually tighten project standards

Start with the whole project and the rules you want new code to meet. A baseline grants a fixed allowance for each existing fingerprint. A second occurrence beyond that allowance goes through the normal severity, confidence and category policy. Fixing an unrelated issue cannot buy room for another fingerprint.

## Adopt and enforce

Run these commands from the project root. Keep the approved baseline in version control. Pass it explicitly in the enforcement job so snapshot creation stays unfiltered. Keep generated reports and snapshots outside the scanned tree, or exclude their paths in both scans. Otherwise adding a baseline file itself changes the inventory.

```sh
lintpile check --shadow --write-baseline ../approved.json
lintpile check --baseline ../approved.json --fail-on warning
```

Run the first command once on the agreed starting revision. Run the second on each proposed change with the approved snapshot from the trusted base revision. Avoid shadow mode in the enforcement job. New warnings must still satisfy configured policy. A full scan includes unchanged dependencies, which matters for graph checks. This workflow also works with a Perforce workspace or an exported file tree.

Use an independent file for each snapshot. `--write-baseline` refuses to
refresh a symbolic link or a file with multiple hard links, even if the other
names are outside the project. Choose a fresh path instead. On platforms
other than Unix and Windows, only fresh paths are supported. Refresh writes in place;
this check does not protect against concurrent changes or interrupted writes.

If a merge leaves two counts for the same fingerprint, `check` and `baseline-diff` reject the snapshot (exit 2), even if the counts agree. Use one count per fingerprint and review the intended allowance against the trusted snapshot. Do not add the counts or let a JSON formatter choose one. Repeated version, fingerprint map or version 3 provenance fields also invalidate the input. Repeated elements of a legacy version 1 array still grant one occurrence.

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

The inventory also records which candidate paths exceed the active clone rule’s 512 KiB limit. This uses the source extension and binary classification before reading clone text, so even an oversized `.tsx` tileset can count. A larger comment can make a duplicate disappear without fixing it. Crossing the limit changes the inventory even for the related file; preview still works, but `--complete` refuses a reduction. Changes that stay above the limit, unrelated assets and disabled clone checks do not trigger this guard. For older snapshots, rescan both revisions with the same build. If a selected clone input is a symlink, changes size during the read, cannot be read or fails UTF-8 decoding, workspace coverage is incomplete and snapshot creation fails.

**Limits.** Use trusted snapshots. Matching evidence does not authenticate files or prove that both checkouts were complete, every input parsed or a native implementation stayed identical across builds. Confirm those conditions before passing `--complete`. Fingerprints ignore line numbers but incorporate paths and matched context or message. Moves between files may look new. Equal replacements with the same fingerprint and multiplicity are indistinguishable. This workflow gates new occurrences, independent of whether they fall on edited lines.

Case-insensitive path collisions use the primary path with `/` separators and the number of other paths. With the same files selected, full and staged scans can share an allowance. Replacing a related file without changing the primary or count can also reuse it. Review the related paths when renaming assets. Older Windows baselines that used `\` in nested collision messages may show the same collision as new. Rescan the trusted revision and review those allowances before updating the baseline. Root-level and existing slash-based fingerprints are unchanged.

With `check_nfc_collisions` enabled, an allowance covers the original path spellings reported together, independent of their order. Adding or replacing a reported path makes the group visible again. When case checks are enabled, only one representative of each case group appears in the NFC finding. Older NFC fingerprints did not identify the related paths. Rescan the trusted revision and review these groups before renewing allowances; the old baseline alone cannot establish membership.

[ESLint bulk suppressions](https://eslint.org/docs/latest/use/suppressions) are a useful precedent for adopting stricter rules and retiring unused allowances.

## Review inline exceptions separately

A change from `lintpile-ignore-next-line[files/final-newline]` to `lintpile-ignore-file[*]` can leave both scans with zero visible findings. To review the permission change, use a pinned, trusted full CLI and supply two regular files containing the accepted and proposed bytes of **one source path**:

```sh
lintpile suppression-diff --path game.py accepted.snapshot proposed.snapshot
```

For example, compare these two Python files (both ending immediately after `1`, without a newline):

```python
# lintpile-ignore-next-line[files/final-newline]
x=1
```

```python
# lintpile-ignore-file[*]
x=1
```

The JSON result reports `new_file_grants: 1`, `new_line_grants: 0` and `new_hidden_findings: 0`. Exit 1 means at least one new grant or newly hidden finding needs review. Exit 0 means no additions under this comparison, not that the source is clean. Exit 2 means the comparison failed, including unavailable comment parsers, missing files, symlinks, binary or invalid UTF-8 data and snapshots over the default text limit. Don't treat 2 as approval.

- Have trusted CI choose the path, collect both snapshots outside the candidate checkout and check every relevant pair. This command does not discover changes or authenticate inputs. For a new file use an empty accepted snapshot if the path alone selects a parser. Handle renames explicitly.
- Both sides use the same compiled-in packs and default targets. Local config and rule directories are not discovered. Remove explicit overrides, including `LINTPILE_CONFIG` and `LINTPILE_RULE_DIRS`. Use the ordinary project scan as well: this review excludes custom rules, workspace diagnostics and baseline allowances. The review itself cannot be suppressed. A justification or issue number is not proof of approval.
- File grants compare distinct IDs, including wildcards. Line grants follow the effective target text, not the line number. Shifting an unchanged block is quiet. Repeated identical targets with grants pair in source order. Editing the target (including an inline comment) or reordering duplicates may require review. Newly hidden per-file findings compare fingerprint and target text with multiplicity. Identical replacements are indistinguishable. As in `check`, comment recognition depends on the language parser and may be incomplete on malformed syntax.
