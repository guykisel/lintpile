# Did the Unreal validator visit the required objects?

A zero exit status or a completed registry search doesn't say which objects a validator checked. For a job that must validate both exports of a package and a plugin asset, write the obligations **before** launching the job. Keep them independent of the enumeration that could omit an object.

Save this synthetic example as `batch.unreal-validation.json`. Run `lintpile check --require-source batch.unreal-validation.json`. Expect one `unreal/validation-omission` for `/Game/Maps/A.Side` because enumeration alone is not a result.

```json
{
  "version": 1,
  "planned": {
    "engine": "5.9.0", "revision": "rev1", "platform": "Win64",
    "validator": "MeshPolicy", "roots": ["/Game/Maps", "/Tools"]
  },
  "required": ["/Game/Maps/A.Main", "/Game/Maps/A.Side", "/Tools/B.B"],
  "observed": {
    "engine": "5.9.0", "revision": "rev1", "platform": "Win64",
    "validator": "MeshPolicy", "roots": ["/Game/Maps", "/Tools"]
  },
  "registry_complete": true,
  "validation_complete": true,
  "objects": [
    {"path": "/Tools/B.B", "stage": "failed"},
    {"path": "/Game/Maps/A.Main", "stage": "passed"},
    {"path": "/Game/Maps/A.Side", "stage": "enumerated"}
  ]
}
```

## Capture one run

This is an opt-in interchange format, not a stock engine report. Use a trusted producer in the project. Lintpile does not launch the editor, resolve redirects, infer the intended selection or certify the producer. Require the report artifact separately; a missing report is not a scan.

1. Declare the exact engine build, revision, target, validator and ordered package roots. Use the same canonical spelling throughout. Resolve exclusions and optional content before declaring `required`. Use unique top-level object paths, not package names. An empty obligation list is allowed.
2. Capture `observed` from the actual run, not by copying `planned`. Within those roots record one row per enumerated object, including extra objects. Join eligibility, execution and result events by object and validator in that run. Use `enumerated` if eligibility wasn't checked, `declined` for an explicit refusal, `eligible` if accepted but not run, `evaluated` if run without a terminal result, or `passed` / `failed` for a recorded result. Do not collapse unknown observations into a known stage.
3. Set each completeness flag only when the respective capture is exhaustive, including reliable end-of-stream evidence. Missing telemetry, a partial registry search or a truncated log cannot establish omissions. An ignored selector with full telemetry can leave an object enumerated but not evaluated. A different actual scope invalidates the comparison.

Incomplete, malformed, duplicate or out-of-scope evidence yields `unreal/validation-evidence-invalid` rather than inferred omissions. With complete evidence, every required object without a terminal result gets its own coverage error, including those not enumerated. **Keep the native result gate**: `/Tools/B.B` failed validation but has full coverage. Fixing the missing coverage alone does not make it a valid asset.
