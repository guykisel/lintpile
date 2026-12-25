---
name: lintpile-supply-chain
description: Review Lintpile dependency and tool changes, provenance, license policy, build-time execution and CI permissions. Use for dependency updates or periodic maintenance.
---

Review the diff against the last reviewed revision. Use [the supply chain checklist](../../../docs/quality-standards.md#supply-chain-review). Inspect manifests, lockfile sources, task definitions, action revisions and tool installation paths before running changed code. Keep third-party sample repositories inert.

Separate what a policy checker reports from what has been independently reviewed. Identify new build scripts, procedural macros and transitive dependencies. Explain why a new tool is needed, what runs automatically, the permissions it receives and how its release and license were verified. For any exception record its scope, justification and revisit condition.

Use the repository's existing verification tasks after review. Report tool versions, target coverage, unsuccessful or skipped checks, policy changes and remaining manual review. Do not print sensitive environment values. Propose unrequested upgrades or new trust decisions separately.
