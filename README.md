# Vetkit

Vetkit is a Rust static analysis framework for repositories that need a portable CLI, structured diagnostics and custom rules. It combines ast-grep and tree-sitter YAML rules with native Rust packs. Use it from a source checkout or vendor a built binary.

## Quick start

Download a binary from [GitHub Releases](https://github.com/guykisel/vetkit/releases) for Windows, Linux or macOS. See [distribution](docs/vendoring-and-distribution.md#github-releases) for architectures, checksums and release instructions.

### Build from source

Install Git, [mise](https://mise.jdx.dev/) and the native compiler toolchain for Rust and tree-sitter. On Windows use the MSVC C++ build tools. Review [mise tasks](mise.toml) before trusting the checkout.

```powershell
mise trust
mise install
mise run verify
```

Use `mise run quick` for typechecking and formatting. Full verification runs check, test, test-rules, lint and vet once each. For optional analysis, run `mise run install-analysis` once, then `mise run matrix`, `mise run coverage` or `mise run semver`. The compatibility check uses the local `origin/main` ref. Fetch it first if stale.

Rust tracks stable with components listed in the [toolchain configuration](rust-toolchain.toml). Development utilities have explicit versions. Cargo uses the checkout's ignored target directory. Run `mise exec -- hk validate` to check [hook configuration](hk.pkl). Installing local Git hooks is optional with `mise exec -- hk install`. Pre-commit runs in check-only mode. Downstream users can consume the [pre-commit manifest](.pre-commit-hooks.yaml) with an installed executable.

## Capabilities and limits

| Pack | Available today | Limits |
|---|---|---|
| files | Encoding, line endings, whitespace, merge markers, suspicious Unicode, path and metadata checks | Trailing-space edits require explicit unsafe opt-in. Review changes to data files. |
| yaml | Embedded structural rules, local overrides, complexity and clone heuristics | Debugger findings are diagnostic only. Custom rules control their own applicability. |
| arch | Cargo, Unity assembly, Unreal module and plugin boundaries, cycles and metrics | Partial scans omit unchanged nodes. Optional and renamed dependency handling is incomplete. |
| unreal | INI, BuildGraph, reflected C++ and package-header analysis | Experimental. Header references and raw XML dependencies need engine validation. Native heuristics may run on generic files. |

All four packs are enabled in the default build. See [architecture](docs/architecture.md) and [distribution](docs/vendoring-and-distribution.md) for standalone or reduced builds.

## Running checks

Run `vetkit context` in the project root to see the host OS and architecture, selected VCS, engine evidence and effective targets as JSON. Explicit targets win. Set `workspace.detect_targets = false` to disable engine discovery, or set `workspace.vcs` independently. See [project discovery](docs/architecture.md#project-discovery) and the [source samples](docs/benchmarking.md#source-samples).

Load [extra YAML rules](docs/rule-authoring.md#loading-extra-rules) with `vetkit check --rule-dir team-rules --rule custom.yaml`. Set `VETKIT_RULE_DIRS` for shared directories or `VETKIT_CONFIG` to select a project configuration.

From a checkout run `mise exec -- cargo run --locked -q -p vetkit-cli -- check --no-cache --format agent`. With the built executable on PATH use the shorter form.

```powershell
vetkit rules --format json
vetkit explain smells/rust-dbg-macro --format json
vetkit check --changed
vetkit check --staged
vetkit check --since main
vetkit check --no-cache --format sarif --output results.sarif
vetkit check --write-baseline .vetkit-baseline.json
vetkit check --baseline .vetkit-baseline.json
vetkit fix --dry-run
```

When you select a module manifest, architecture checks include unchanged manifests and report cycles and boundaries involving the selection. Git staged checks use index blobs for both sets of files and working-tree policy. Staged writes and mixed VCS and explicit path scopes are refused. Keep a full scan in CI for other workspace checks. Perforce and Lore adapters require the corresponding tools and local integration testing.

For file diagnostics, put `vetkit-ignore[rule/id]` in a comment on the same line. Use `vetkit-ignore-next-line[rule/id]` or `vetkit-ignore-file[rule/id]` for wider scope. The default CLI recognizes comments through the language parser. Without a grammar, put the directive immediately after a leading `//`, `#`, `--` or `;` comment prefix at the top of the file.

`check` exits 0 when policy permits, 1 for blocking findings and 2 for execution errors. An advisory finding can have error severity. See the [workspace configuration](vetkit.toml) and [generated schema](schemas/vetkit.config.schema.json). Unknown configuration fields fail loading. Version 2 baselines track duplicate occurrences and accept version 1 input.

`fix --dry-run` counts prospective changes. Use `fix` on reviewed paths and inspect the diff. Unsafe edits require `--unsafe-fixes`. Validation applies per file and does not roll back earlier files on a later failure.

## License

Vetkit is available under the [MIT License](LICENSE-MIT) or [Apache License 2.0](LICENSE-APACHE), at your option. Unless explicitly stated otherwise, contributions are offered under these same terms. Third-party components retain their own licenses.

## Contributor guides

- [Agent workflow](AGENTS.md) and [rule authoring](docs/rule-authoring.md)
- [Quality standards](docs/quality-standards.md) and [benchmarking](docs/benchmarking.md)
- [Dogfood rule research and counterexamples](docs/dogfood-research.md)
- [Known-problem corpus](docs/benchmarking.md#known-problem-corpus) with upstream fixtures, paired exercises and solutions, and Unreal project source
- [Sync and scan a repository](docs/benchmarking.md#scan-any-git-repository) with `mise run scan-repo pre-commit/identify`
- [Game and asset samples](docs/benchmarking.md#games-and-content-libraries) for Tiled, glTF, Defold, libGDX and LÖVE
- [Unicode and string checks](docs/benchmarking.md#unicode-and-string-checks) for byte spans, columns and snippets
- [Roadmap](docs/roadmap.md), [engineering decisions](docs/decisions.md) and [historical audit](docs/project-audit-2026-12-23.md)
- [Prior art](docs/prior-art-and-best-practices.md) and [research notes](docs/research-landscape-and-theory.md)
