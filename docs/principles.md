# Vetkit project principles

Use these principles to choose work, design features and review changes. They describe the direction of the project. For current behavior see the [architecture](architecture.md). For evidence required to claim support see the [product requirements](requirements-review.md).

## Prioritize gaps in coverage

Start with a failure someone can act on. Compare the closest existing tools against a failing example and a similar valid one. Describe what a Vetkit user would learn that they cannot readily learn today.

Give priority to missed failures and to proven checks that can reach an underserved stack or domain. A check for a missing build artifact might transfer from one CI system to another. Reuse the rule's intent and verify how the second system actually passes artifacts between jobs.

Equivalent coverage is a low priority today. Consider consuming an existing diagnostic where practical. Revisit implementation as user needs, deployment constraints or the cost of integration change. Record the reason in the [rule review](rule-audit.md#review-a-proposed-rule).

## Keep project context composable

A repository can contain several projects with different policies. Resolve context at the scope where it applies. Let explicit settings override discovery, explain which evidence selected a value and report ambiguity. Keep these dimensions independent.

| Dimension | Design question |
| --- | --- |
| Version control | Which bytes are being checked, from a Git index, a Perforce shelf, a Lore workspace or an export without VCS metadata? |
| Operating system | Where does analysis run and where will the product run? |
| Filesystem | What case, path, link and naming rules apply at the source and destination? |
| Language | Which grammar and language version apply to this file? |
| Game engine | Which project owns the file, and does it use Unreal, Unity, another engine or none? |
| Technology stack | Which frameworks, build tools, SDKs and versions determine behavior? |
| Focus area | Is the team assessing correctness, performance, portability or another concern? |

For example, a Linux worker can check a Windows package for case collisions. The destination determines which names collide. The worker's filesystem determines which files it can read. Test both assumptions independently.

## Organize rules by purpose

Group rule sources, fixtures and documentation by the problem or domain they serve. Let users find and configure Unreal checks together and review performance across engines. Keep language, applicability and focus area visible. A change from YAML to Rust should preserve rule identity, configuration, suppressions and baselines.

Keep product-specific behavior in adapters. Share policy across them when the underlying contract matches. Model relationships across source, assets, configuration, builds and delivery. If a texture disappears, an unchanged level referencing it can become invalid. Report both locations and include the dependency when deciding what to recheck.

## Make results trustworthy

- Separate findings, coverage and enforcement. Show skipped inputs and unavailable capabilities even when policy passes.
- Identify the snapshot, relevant configuration, versions and target so someone can reproduce a result. Disclose when settings and analyzed files come from different snapshots.
- Explain the evidence, impact and remedy to people. Give editors, agents and CI stable identifiers and versioned structured output. Plan migrations for incompatible changes.
- Keep ordinary checks local, offline and read-only. Require explicit intent for writes, executable extensions and data export. Validate fixes against behavior and repeated application. See the [quality standards](quality-standards.md).

## Support gradual adoption at scale

Let teams start with a single check, vendor selected packs, add private rules and ratchet policy against a baseline. Keep optional integrations optional for standalone and disconnected use.

Measure time, memory and I/O on representative projects. Bound resource use and make incomplete work visible. Compare incremental, cached and parallel results with a full scan of equivalent inputs under the same reporting scope.

## Review a change

Identify the user benefit, the assumptions the change depends on and a realistic case where those assumptions differ. Test the combinations that could change the result. Document unsupported cases and record lasting trade-offs in [engineering decisions](decisions.md).
