# Check project dialogue without a custom binary

Run these commands **from this directory** with the stock CLI on PATH.
The two `.py` files are inert facts written in Python call syntax. Never
import or execute them. No adapter is needed to check them.

```sh
lintpile explain state-keys/possible-typo --format json
lintpile explain dialogue/copied-guard --format json
lintpile check --no-cache --shadow --format json dialogue.py quest.py
```

Stop if a command fails. Expect two warnings in [dialogue.py](dialogue.py):

- The [configuration](lintpile.toml) connects `read_flag` to `write_flag`.
  The read of `port: harbour repaired` has no exact writer but resembles
  `port: harbor repaired` in [quest.py](quest.py). Add the read spelling
  to `external_keys` for a key supplied by another system. Only the
  copied-guard warning should remain.
- The [local rule](gates/choice.yaml) sees two destinations with separate
  rewards and follow-ups but the same hiding condition. Each `option` lists
  destination, hidden-by flag, assigned flag and follow-up prerequisite.
  Both orders are supplied so either sibling can be the model. If both
  follow-ups require the map, the evidence for independent gates disappears.
  This is a review prompt, not proof that a choice is unreachable.

The spelling check sees the **declared inventory**, not every script on disk.
Keep it complete. The guard check sees only the supplied pair. Removing both
`[linters.*]` sections leaves built-ins active. No fixes are supplied.

## Optional trusted conversion

The [example exporter](export.py) demonstrates how to prepare facts when
your game does not already provide them. Run only a reviewed copy with
trusted policy files. Config discovery never runs it. From this directory,
with Python 3.11+ and a **new** output path outside the source tree:

```sh
python -I -B export.py text fixtures/text ../dialogue-check
```

Use the commands above in the output directory **only on success**. Regenerate
after every input or policy change. A warm cache can detect changed facts
but cannot detect a stale export. Locations refer to the facts, not to the
original dialogue. Do not use this example to certify staged changes.

- `text` accepts only the two-starter layout and simple read/write forms in
  the [historical paired cases](https://github.com/guykisel/lintpile/blob/617a0ac1fc596adc2f9f7a22159fa1b9a816dc3f/crates/lintpile-cli/tests/regression/endless_sky.rs).
  It rejects unexpected structure rather than guessing about control flow.
- `data fixtures/data` uses an independent synthetic TOML layout: each
  [choice](fixtures/data/story.toml) names a destination whose reward is
  in a [second file](fixtures/data/quest.toml). It needs no jump analysis.

These are project conventions, not a shared grammar or plugin API.
[Integration tests](../../scripts/test_dialogue.py) compare the text export
with the supplied facts and exercise both formats offline.

## Older binary with only YAML support

The Windows [Vetkit v0.1.0 release](https://github.com/guykisel/lintpile/releases/tag/v0.1.0)
predates `state_keys`. Use [portable.toml](portable.toml) explicitly instead.
Check registration first: this version can skip missing directories.

```sh
vetkit --config portable.toml explain dialogue/condition-key --format json
vetkit --config portable.toml explain dialogue/copied-guard --format json
vetkit --config portable.toml check --no-cache --shadow --format json dialogue.py quest.py
```

Here the **exporter** joins reads and writes. It supplies `nearby` only if
deleting one interior letter from the read gives one distinct writer.
The [YAML rule](spelling/condition.yaml) checks that neither an exact writer
nor an external provider exists (the two booleans). Regenerate to change
either. Unlike the current check, this does not link back to a writer,
recognize adjacent swaps or react to edits to `quest.py` alone.
