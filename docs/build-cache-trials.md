# Did the build reuse stale output?

A shader profile can change without a source edit. A cooker can be replaced at the same path with the same version string. Check whether the **delivered bytes** changed as expected, not just whether the build succeeded or reported a hit.

Save one trusted trial per action and output as `cook.lintpile-build-trial.json`. Run `lintpile check --require-source cook.lintpile-build-trial.json` with the `arch` pack enabled. The suffix opts in; Lintpile reads the record, never runs the build or opens referenced artifacts.

```json
{
  "version": 1,
  "complete": true,
  "factor": "profile",
  "decision": {"kind": "hit", "seed_key": "k1", "warm_key": "k1"},
  "seed":   {"context": "shader1", "input": "a", "producer": "run1", "output": "x"},
  "warm":   {"context": "shader1", "input": "b", "producer": "run1", "output": "x"},
  "clean":  {"context": "shader1", "input": "b", "producer": "run2", "output": "y"},
  "repeat": {"context": "shader1", "input": "b", "producer": "run3", "output": "y"}
}
```

This example reports `arch/stale-build-reuse`. The warm request received the old bytes even though two independent builds of the new profile agreed on different bytes. After including the profile in the key, a miss followed by execution should produce `"decision": {"kind":"executed"}` with a new warm producer (`run4`) and output `y`. That trial is quiet.

## Collect comparable evidence

1. Start from a clean successful execution (`seed`). Change exactly one `factor`: `source` (selected source content), `profile` (selected settings) or `tool` (resolved executable content). Repeat with reuse enabled (`warm`). Force two independent fresh executions (`clean`, `repeat`) with the changed input, isolated output directories and no local or remote reuse.
2. For each request, record `context` identifying the action, target, other inputs, arguments and output slot, excluding the tested factor. Record `input` for the **requested** factor, `producer` identifying the execution that actually produced the returned artifact, and `output` identifying its bytes. Use stable opaque identifiers, not paths, version strings, raw environment values or secrets. The short tokens above stand for trusted identities, for example content digests. Do not infer producer identity from byte equality.
3. Get the warm decision from producer or scheduler evidence. For `hit`, require an observed lookup and matching effective seed and warm keys in the same cache namespace. For `{"kind":"skipped"}`, verify the scheduler retained the seed artifact without executing the producer. For `{"kind":"executed"}`, verify a new execution, including a miss or bypass. For `retained`, distinguish the warm invocation from the earlier writer as described below. A scheduler skip is **not** a cache hit.
4. Set `complete` only after verifying all four observations, trace coverage and isolation. A changed context, unstable clean results, unsupported format or inconsistent provenance yields `arch/invalid-build-trial`, not a stale-output claim. A matching warm output is quiet even when a change did not affect the bytes. Treat a missing report as a separate CI collection failure.

For a Cargo cooker, capture an independent invocation marker in the build script. Compare the generated asset from a reused target directory with two fresh targets. Watching `cargo::rerun-if-env-changed=COOKER` tracks the path variable, not replacement of the executable at that path. Test `cargo::rerun-if-changed` on the resolved executable with a later modification time. Cargo freshness is timestamp-sensitive; this does not cover preserved timestamps or establish a remote cache key.

The check trusts the exporter and cannot prove determinism, authenticate a trace or identify which key component is missing. Keep the action log and artifact inventory for investigation. No inference about other targets or inputs follows from a quiet trial.

## When the generator runs but keeps an old asset

Suppose a texture cooker runs with a new crop setting but only writes its output if the destination does not exist. To try this case, replace the `decision` in the example above with:

```json
{
  "kind": "retained",
  "invocation": "run4",
  "owner": "generator",
  "guard": "exists",
  "delivery": {
    "kind": "consumed", "output": "x",
    "verification": {"kind": "none"}
  }
}
```

This reports `arch/stale-build-reuse` at the trial file. The invocation is new, but the consumer received `x` from the original writer `run1`, not `y` from the clean controls. It does not say that every existence check is unsafe. The rule uses supplied observations rather than guessing ownership, persistence or consumption from a source expression.

- Record `retained` only when the warm invocation ran, tested this persistent destination and left the seed writer and bytes in place. Identify the invocation separately from **all three** writers. If cleanup or rewriting produced new output, use `executed` and record the new writer. Use `owner: "generator"` for required regenerated bytes or `"artist"` for a user-owned seed that should survive. The latter is quiet.
- Record the actual guard: `exists` for presence alone or `source_key` for a destination keyed only by unchanged source content, not the profile or tool. `byte_match` and `validated_digest` require comparison of stored bytes with the current expected bytes or their digest. A digest in a filename alone is not validation. A claimed validated match that disagrees with the clean pair is invalid evidence.
- For `consumed`, measure `output` at the consumer, not merely at the destination. Use `verification: {"kind":"none"}` for no check, `{"kind":"destination","expected":"x"}` for a circular reference measured from the retained artifact itself, or `{"kind":"independent","expected":"y","enforced":false}` for an independent current check whose failure did not prevent use. All three report the stale delivery above, with different advice. An enforced independent check cannot both fail and allow consumption.
- If a current independent mismatch prevented use, replace the entire `delivery` with `{"kind":"blocked","expected":"y"}`. Use `{"kind":"unused"}` for proven non-consumption. Both are quiet for stale delivery, not proof of successful generation. Unknown ownership, a missing consumer trace or a record from the wrong transformation cannot establish the claim. Mark incomplete trials accordingly. For byte-preserving handoffs see [payload verification](game-analysis.md#verify-byte-preserving-deliveries).

## When a sprite rename leaves an old atlas key

A cooker combines `art/*.tile` into one atlas and uses each filename stem as a sprite key. Rename `red fox.tile` to `sky owl.tile` without changing its bytes (`11`) or modification time. The current build graph lists the new name, but the scheduler skips the cooker. Reading the `atlas` member of the warm package still yields `red fox:11`. Both clean packages contain `sky owl:11` instead.

Record the requested **selection** as `source`. Here `fox-list` and `owl-list` stand for different selections, even though both have one tile with identical content. The `output` strings stand for the bytes read back from the packaged member, not the ZIP container.

```json
{
  "version": 1,
  "complete": true,
  "factor": "source",
  "decision": {"kind": "skipped"},
  "seed":   {"context": "atlas", "input": "fox-list", "producer": "run1", "output": "red fox:11"},
  "warm":   {"context": "atlas", "input": "owl-list", "producer": "run1", "output": "red fox:11"},
  "clean":  {"context": "atlas", "input": "owl-list", "producer": "run2", "output": "sky owl:11"},
  "repeat": {"context": "atlas", "input": "owl-list", "producer": "run3", "output": "sky owl:11"}
}
```

This reports `arch/stale-build-reuse`. For this cooker, hash an unambiguous encoding of the sorted pairs of relative tile name and content digest. Include the empty list when the last tile disappears. If order affects the output, preserve the cooker's actual order instead. A count or a list of content digests alone hides this rename: identical `input` values across all four rows yield `arch/invalid-build-trial`.

To test a repair, keep the individual tile dependencies and also make the atlas depend on a manifest of selected names. Refresh it before the scheduler decides whether to cook, writing only when its contents change. Repeat the rename and an unchanged build.

As a control, try a cooker that packs only the tile bytes. Give that recipe its own context and keep the two distinct selections. With `11` in every `output`, the skip is quiet. Neither a glob nor a leftover file proves stale delivery. This trial concerns one consumed aggregate, not permission to remove individual products.

## Reproduce a local scheduler skip

From a trusted checkout, [the offline experiment](../experiments/build_trial.py) compiles and runs only its own small Rust cooker and generated consumer in a temporary directory. Use a shell that redirects stdout as UTF-8, for example PowerShell 7.4+ or Bash:

```sh
mise exec -- python experiments/build_trial.py tool > untracked.lintpile-build-trial.json
mise exec -- python experiments/build_trial.py tool --tracked > tracked.lintpile-build-trial.json
mise exec -- cargo run --locked -q -p lintpile-cli -- check --require-source untracked.lintpile-build-trial.json tracked.lintpile-build-trial.json
```

On Cargo 1.100.1 the first trial reproduces stale reuse; the second watches the executable and stays quiet. Substitute `profile` for `tool` to test a caller setting with and without a rerun declaration. The fixture always checks an unchanged rebuild first. Cargo reports the script output directory even when reusing it, so the script also records an invocation marker outside the generated asset. Only the controlled fixture uses `context: fixture`. Real records must establish matching inputs independently. Keep examples out of routine scans after testing.

To isolate the generator branch from scheduling, track a changed tile in both trials. The first keeps the existing asset. The second rewrites it. The experiment checks the actual executable’s embedded asset against the output file. Only the first trial should report stale reuse:

```sh
mise exec -- python experiments/build_trial.py source --tracked --retain-existing > retained.lintpile-build-trial.json
mise exec -- python experiments/build_trial.py source --tracked > rewritten.lintpile-build-trial.json
mise exec -- cargo run --locked -q -p lintpile-cli -- check --require-source retained.lintpile-build-trial.json rewritten.lintpile-build-trial.json
```
