---
name: lintpile-release
description: Use for lintpile release readiness, vendoring, standalone builds or API compatibility checks.
---

1. Read docs/vendoring-and-distribution.md and docs/architecture.md. Record the candidate revision and baseline. Check package manifests and feature gates. [Review placement](../../../AGENTS.md#reviewing-placement) of skills, rule packs and modules.
2. Run mise run verify, mise run features, mise run matrix and mise run schema-check. Run mise run semver for core after confirming origin/main is the intended baseline. For another revision pass --baseline-rev directly to cargo semver-checks via mise exec.
3. Build standalone targets and the reduced CLI in a clean temporary checkout. Test offline after fetching locked dependencies. Report which checks ran and any publication blockers. Do not tag or publish during readiness checks.
