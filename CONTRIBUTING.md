# Contributing to Vetkit

Use the [project principles](docs/principles.md) when proposing, implementing or reviewing changes. Explain the gap you are addressing and which project contexts you tested.

Vetkit is distributed under the [MIT License](LICENSE-MIT) or [Apache License 2.0](LICENSE-APACHE) at the recipient's option. Submit only material you can contribute under those terms.

Want to try a studio rule first? The [customization walkthrough](docs/customizing-vetkit.md) uses a small Python build helper. You can run it without an engine, a game checkout or a vendor SDK. You can keep the result in your own repository.

## Report a problem

For an issue or pull request, include the Vetkit version or revision, OS, invocation, expected result, actual diagnostic and exit code. Supply the smallest example you are free to share. For a game build, include the target, host, engine version and the earliest stage where the failure is observable. For source control, say whether the input is a working copy, staged snapshot or shelf.

Replace studio identifiers, asset paths, credentials and proprietary material with invented examples. A tiny dependency graph or fictional asset inventory is often enough. Keep private SDK documentation, production traces and complete build logs out of public reports.

## Contribute a change

Use the [research and evaluation workflow](docs/research-workflow.md) when recommending a tool, choosing a design or changing behavior that users rely on. Start with the decision and finish by recording the evidence and any worthwhile follow-up. A small change can use a short PR note.

1. Check the [roadmap](docs/roadmap.md) and existing issues for related work. State which inputs the check needs and how it behaves with incomplete data.
2. Add a failing example and a similar case that should stay quiet. For fixes, include expected bytes and verify a second pass. For performance changes, record [comparable measurements](docs/benchmarking.md).
3. Follow the [rule guide](docs/rule-authoring.md) and [architecture](docs/architecture.md). Keep default builds independent of studio services. Prefer a small adapter and synthetic fixture when a real engine integration requires licensed tools.
4. Run the [quality checks](docs/quality-standards.md) and report results and any untested platform assumptions. Include a before-and-after diagnostic when changing the CLI.

See [development checks and architecture](docs/development.md) for local verification and [extension options](docs/extending-vetkit.md) for downstream integrations.
