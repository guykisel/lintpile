# Contributing to Lintpile

Use the [project principles](docs/principles.md) when proposing, implementing or reviewing changes. Explain the gap you are addressing and which project contexts you tested.

Lintpile is distributed under the [MIT License](LICENSE-MIT) or [Apache License 2.0](LICENSE-APACHE) at the recipient's option. Submit only material you can contribute under those terms.

Use individual games to discover failures and build test cases. Propose a built-in check for a shared engine, tool, format or convention only when you can explain how it applies to independent projects. Keep a single game’s grammar and policy in a [project-owned rule pack](docs/customizing-lintpile.md#choose-the-extension-point), even when the check would be opt-in.

Want to try a studio rule first? The [customization walkthrough](docs/customizing-lintpile.md) uses a small Python build helper. You can run it without an engine, a game checkout or a vendor SDK. You can keep the result in your own repository.

## Report a problem

For an issue or pull request, include the Lintpile version or revision, OS, invocation, expected result, actual diagnostic and exit code. Supply the smallest example you are free to share. For a game build, include the target, host, engine version and the earliest stage where the failure is observable. For source control, say whether the input is a working copy, staged snapshot or shelf.

Replace studio identifiers, asset paths, credentials and proprietary material with invented examples. A tiny dependency graph or fictional asset inventory is often enough. Keep private SDK documentation, production traces and complete build logs out of public reports.

## Contribute a change

Use the [research and evaluation workflow](docs/research-workflow.md) when recommending a tool, choosing a design or changing behavior that users rely on. Start with the decision and finish by recording the evidence and any worthwhile follow-up. A small change can use a short PR note.

1. Use the [roadmap](docs/roadmap.md#which-change-to-pick-next) to distinguish building an analysis from making rules easier to register or verify. Check existing issues for related work. Before adding new machinery, check the [capability inventory](docs/architecture.md#capability-inventory).
2. Match the evidence to the change using the [verification table](docs/quality-standards.md). Report results and untested assumptions. Include a before-and-after diagnostic when changing CLI reporting.
3. For checks, describe the required inputs and behavior with incomplete data. Follow the [rule guide](docs/rule-authoring.md) and [architecture](docs/architecture.md). Keep default builds independent of studio services. Prefer a small adapter and synthetic fixture when a real engine integration requires licensed tools.

See [development checks and architecture](docs/development.md) for local verification and [extension options](docs/extending-lintpile.md) for downstream integrations.

## Choosing and testing tools

Before adding automation, check whether a maintained tool already covers the job.
Document any gaps in the pull request and keep custom code focused on Lintpile's requirements.

- Implement functionality that ships to Lintpile users in Rust.
- Use Python 3.11+ for repository automation. Tests and experiments can use locked
  development packages. Exercise the Rust implementation rather than duplicating
  product logic in Python. Keep platform-specific wrappers small and put disposable
  research in `experiments/`. For [retained Rust comparisons](experiments/rust/README.md),
  use the independent workspace and run `mise run rust-experiments`.
- Require regression tests for automation that can merge, publish, overwrite or delete.
  Exercise refusal paths and verify what remains unchanged. Use temporary directories,
  local remotes or mocks so tests cannot affect a real checkout or service.

Run `mise run check-python` for Ruff linting and formatting checks, ty type checking and
offline test discovery. This is part of `mise run verify`. Both tools check scripts and
experiments. Examples and intentional rule fixtures stay outside their scope.
Add tests as `scripts/test_*.py`. After `mise run check-python` provisions the
locked environment, run just the tests with
`mise exec -- uv run --locked --offline python -B -m unittest discover -s scripts`.
Append `-p test_hook_facts.py` to run a single module.
The separate [release signature integration test](scripts/integration_release_tag.py)
requires Git and ssh-keygen. It runs in full local verification and on Linux CI.

Keep dependencies for development in the `dev` group in [pyproject.toml](pyproject.toml).
Commit [uv.lock](uv.lock) after changing them. Use `mise exec -- uv run --locked ruff format`
to format the utilities. Document how to run helpers that need packages, as in
[hook research](docs/config-inventory.md). Keep scripts invoked by plain Python
or an embedded editor independent of the development environment.
