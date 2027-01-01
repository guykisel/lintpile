# Lintpile

Lintpile is an **experimental command-line linter** for source code, configuration files and game assets.

The project explores what a linter can catch before a build. Like [ESLint](https://eslint.org/), Lintpile uses syntax trees to match code patterns. It combines [ast-grep](https://ast-grep.github.io/) rules with checks that read configuration files, follow dependencies and inspect binary assets.

Coverage varies by language and engine. Expect false positives and missed issues. A clean scan doesn’t replace a build or tests.

[Documentation](https://guykisel.github.io/lintpile/) · [Rule catalog](https://guykisel.github.io/lintpile/#rules) · [Troubleshooting](https://guykisel.github.io/lintpile/#guides) · [Project principles](docs/principles.md)

## How Lintpile compares

- **Match code in context.** A text search for `LoadObject` finds calls and comments alike. For Unreal Engine 5 projects, Lintpile’s [synchronous load rule](crates/lintpile-unreal/src/cpp/patterns/unreal-cpp.yaml) flags calls inside `Tick` but skips comments and calls inside `sizeof`. Use a profiler to measure the impact on frame time.
- **Check references across files.** A TOML parser accepts `action = "jump_haevy"` as a valid string. Lintpile can compare it with a [JSON catalog of actions](docs/customizing-lintpile.md#closed-identifier-catalogs) and suggest `jump_heavy`. If you rename an action in the catalog, Lintpile can flag broken references in files you didn’t edit.
- **Inspect engine files directly.** Lintpile can [read Unreal package headers](docs/benchmarking.md#unreal-package-versions) to spot a truncated `.uasset` without opening the editor. A header check can’t tell you whether the whole asset will load.

## Quick start

Run `lintpile check` from a project directory. It reports findings without editing the files it checks. If you don't have the CLI, [download or build it](#install-lintpile).

### Catch an editor dependency before shipping

Unity’s [Project Auditor](docs/project-auditor.md) inspects compiled code and imported assets. Lintpile can flag a runtime assembly’s dependency on an editor assembly using just the `.asmdef` file and a project rule. No Unity installation is required.

In an empty directory outside the Lintpile checkout, save these two files as UTF-8 with LF line endings:

`lintpile.toml`

```toml
[[linters.arch.boundaries]]
from = 'Game.Runtime'
forbid = ['Game.Editor']
```

`Game.Runtime.asmdef`

```json
{"name":"Game.Runtime","references":["Game.Editor"]}
```

Run `lintpile check` in that directory. It exits **1** and reports:

```text
error[arch/forbidden-dependency]: module `Game.Runtime` must not depend on `Game.Editor`: violates configured architectural layer boundary
  --> Game.Runtime.asmdef
```

Change `"references":["Game.Editor"]` to `"references":[]` and run `lintpile check` again. It exits **0** with no findings.

To see what else the `arch` pack checks, open the [rule catalog](https://guykisel.github.io/lintpile/#rules), select `arch` and choose the `dependencies` tag. Expand [arch/forbidden-dependency](https://guykisel.github.io/lintpile/#rule-arch/forbidden-dependency) to see how the check works. For the rule in your local build, run `lintpile explain arch/forbidden-dependency`.

### Install Lintpile

For prebuilt binaries, choose a `lintpile-*` archive from [GitHub Releases](https://github.com/guykisel/lintpile/releases) and [verify the download](docs/vendoring-and-distribution.md#verifying-downloads). The older `vetkit-*` archives predate the rename.

To build from source, install Git, [mise](https://mise.jdx.dev/) and a native compiler toolchain (MSVC C++ build tools on Windows).

```sh
git clone https://github.com/guykisel/lintpile.git
cd lintpile
```

Review [mise.toml](mise.toml) before trusting the checkout. Then run:

```sh
mise trust
mise install
mise exec -- cargo build --locked -p lintpile-cli
```

The executable is `target/debug/lintpile` (`target/debug/lintpile.exe` on Windows). Use its absolute path in place of `lintpile` in the example above.

## Running checks

```sh
lintpile check --changed
lintpile check --staged
lintpile rules
lintpile explain arch/forbidden-dependency
lintpile fix --diff
```

`fix --diff` previews edits. An empty patch can mean the edit requires opt-in or the finding has no automatic fix. [Compare two BOM cases](docs/cli.md#previewing-and-applying-fixes). **`lintpile fix` writes files.** See the [CLI guide](docs/cli.md) for configuration, safe previews, baselines and migration.

## Source coverage and CI

Adding Lintpile to an existing game? [Record a baseline and gate new findings](docs/ratcheting.md#adopt-and-enforce). If an error doesn’t block the build, [check the enforcement policy](docs/cli.md#scan-scope-and-policy).

`lintpile check` exits 0 when policy permits, 1 for blocking findings and 2 for execution errors. Use `lintpile check --require-source` to block when expected source files exceed the size limit, look like binary data or contain invalid UTF-8. See [coverage reporting](docs/cli.md#source-coverage-and-ci) for details.

## Research

Lintpile is also a [research platform](docs/principles.md#use-lintpile-as-a-research-platform) for testing ideas about static analysis. Can a check tell a path passed to an Unreal loader from one logged on the same line? [Try the experiment](docs/rule-testing-strategy.md#does-the-rule-belong-in-yaml-or-rust) with `mise run test-rule-quality` from a [development checkout](docs/development.md).

## Development

Lintpile is written in Rust. It combines YAML rules using ast-grep and tree-sitter with native checks for files, dependencies and engine-specific formats.

- [Supported checks and limitations](docs/cli.md#capabilities-and-limits)
- [Write a project rule](docs/customizing-lintpile.md)
- [Contribute or report a problem](CONTRIBUTING.md)
- [Find a guide by task](docs/README.md) · [Development setup](docs/development.md)

Lintpile is independent of the author’s employer and does not represent its views.

## License

Lintpile is available under the [MIT License](LICENSE-MIT) or [Apache License 2.0](LICENSE-APACHE), at your option. Unless explicitly stated otherwise, contributions are offered under these same terms. Third-party components retain their own licenses.
