# Contributing to Lintpile

As you work, [look for reusable pieces](docs/principles.md#make-the-next-check-easier-to-build). What could the next contributor compose or test independently instead of solving the same problem again?

Use the [project principles](docs/principles.md) when proposing, implementing or reviewing changes. Explain the gap you are addressing and which project contexts you tested.

Lintpile is distributed under the [MIT License](LICENSE-MIT) or [Apache License 2.0](LICENSE-APACHE) at the recipient's option. Submit only material you can contribute under those terms.

Use individual games to discover failures and build test cases. Propose a built-in check for a shared engine, tool, format or convention only when you can explain how it applies to independent projects. Keep a single game’s grammar and policy in a [project-owned rule pack](docs/customizing-lintpile.md#choose-the-extension-point), even when the check would be opt-in.

Want to try a studio rule first? The [customization walkthrough](docs/customizing-lintpile.md) uses a small Python build helper. You can run it without an engine, a game checkout or a vendor SDK. You can keep the result in your own repository.

## Report a problem

For an issue or pull request, include the Lintpile version or revision, OS, invocation, expected result, actual diagnostic and exit code. Supply the smallest example you are free to share. For a game build, include the target, host, engine version and the earliest stage where the failure is observable. For source control, say whether the input is a working copy, staged snapshot or shelf.

Replace studio identifiers, asset paths, credentials and proprietary material with invented examples. A tiny dependency graph or fictional asset inventory is often enough. Keep private SDK documentation, production traces and complete build logs out of public reports.

## Contribute a change

Use the [research and evaluation workflow](docs/research-workflow.md) when recommending a tool, choosing a design or changing behavior that users rely on. Start with the decision and finish by recording the evidence and any worthwhile follow-up. A small change can use a short PR note.

1. Check the [roadmap](docs/roadmap.md) and existing issues for related work. State which inputs the check needs and how it behaves with incomplete data.
2. Add a failing example and a similar case that should stay quiet. For fixes, include expected bytes and verify a second pass. For performance changes, record [comparable measurements](docs/benchmarking.md).
3. Follow the [rule guide](docs/rule-authoring.md) and [architecture](docs/architecture.md). Keep default builds independent of studio services. Prefer a small adapter and synthetic fixture when a real engine integration requires licensed tools.
4. Run the [quality checks](docs/quality-standards.md) and report results and any untested platform assumptions. Include a before-and-after diagnostic when changing the CLI.

See [development checks and architecture](docs/development.md) for local verification and [extension options](docs/extending-lintpile.md) for downstream integrations.

## Choosing and testing tools

Before adding automation, check whether a maintained tool already covers the job.
Document any gaps in the pull request and keep custom code focused on Lintpile's requirements.

- Implement functionality that ships to Lintpile users in Rust.
- Use Python 3.11+ and the standard library for repository automation in `scripts/`.
  Keep platform-specific wrappers small and put disposable research in `experiments/`.
- Require regression tests for automation that can merge, publish, overwrite or delete.
  Exercise refusal paths and verify what remains unchanged. Use temporary directories,
  local remotes or mocks so tests cannot affect a real checkout or service.

Run `mise run check-python` for Ruff linting and formatting checks, ty type checking and
offline test discovery. This is part of `mise run verify`. Both tools check scripts and
experiments. Examples and intentional rule fixtures stay outside their scope.
Add tests as `scripts/test_*.py` and run them alone with
`mise exec -- python -B -m unittest discover -s scripts`.
The separate [release signature integration test](scripts/integration_release_tag.py)
requires Git and ssh-keygen. It runs in full local verification and on Linux CI.

Keep dependencies for development in the `dev` group in [pyproject.toml](pyproject.toml).
Commit [uv.lock](uv.lock) after changing them. Use `mise exec -- uv run --locked ruff format`
to format the utilities. Individual scripts must still run with plain Python.
