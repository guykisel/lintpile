# Distribution and offline builds

Include Vetkit's [MIT license and copyright notice](../LICENSE) with source and binary distributions. Retain required third-party notices separately. The workspace dependency allowlist governs dependency selection and does not relicense those dependencies.

Build from the workspace with Git, mise, the stable Rust compiler and a native C++ toolchain. The examples use PowerShell and the checkout-local target directory configured by [mise](../mise.toml). Run [quality checks](quality-standards.md) first.

## Single executable

```powershell
mise exec -- cargo build --locked --release -p vetkit-cli
mise exec -- cargo build --locked --release -p vetkit-cli --no-default-features --features "files,arch"
```

The first command enables files, YAML, architecture and Unreal. The second builds a smaller variant without tree-sitter. They write the same executable name. Copy each artifact before building the other variant.

Embedded YAML packs require no companion directory. Configured local rules can override them. VCS operations require the corresponding external client. To test the packaging contract, copy only the resulting executable into an empty directory, list rules, check a small fixture and inspect a dry run with networking disabled. Verify runtime dependencies on each supported OS before distributing an artifact.

## Standalone binaries

```powershell
mise exec -- cargo build --locked --release -p vetkit-files --features standalone --bin vetkit-files
mise exec -- cargo build --locked --release -p vetkit-arch --features standalone --bin vetkit-arch
mise exec -- cargo build --locked --release -p vetkit-yaml --features standalone --bin vetkit-smells
mise exec -- cargo build --locked --release -p vetkit-unreal --features standalone --bin vetkit-unreal
```

These binaries share the application runner and register only their pack. Validate the available IDs with `rules --format json`. The standalone Unreal binary does not include the declarative C++ pack.

## Offline source bundle

1. In an isolated release copy, run `mise exec -- cargo vendor --locked vendor`. Capture the source-replacement TOML printed to stdout. Merge it into the release copy's Cargo configuration. Preserve existing target and registry settings.
2. Include the workspace sources, lockfile, rule directories, configuration, vendor tree and required notices. Provision Rust, its components, the native compiler and build tools independently.
3. In another clean environment with an empty Cargo home and no network, run `mise exec -- cargo build --release --frozen -p vetkit-cli`. Run the binary smoke tests. A populated developer cache can mask missing configuration.

See [Cargo vendoring](https://doc.rust-lang.org/cargo/commands/cargo-vendor.html) for the source configuration format.

## Registry status

Internal workspace dependencies declare versions and inherit the MIT license identifier. Publication still needs registry availability in dependency order, verification of notices in each archive and packaged YAML sources. The embedded files are currently outside the YAML crate directory. Review `cargo package --list` through mise and verify extracted archives before announcing registry support. Track this separately from binary builds in the [roadmap](roadmap.md).
