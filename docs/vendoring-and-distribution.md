# Distribution and offline builds

Include Vetkit's [MIT](../LICENSE-MIT) and [Apache-2.0](../LICENSE-APACHE) license texts in release archives. Retain required third-party notices separately. The workspace dependency allowlist governs dependency selection and does not relicense those dependencies.

Build from the workspace with Git, mise, the stable Rust compiler and a native C++ toolchain. The examples use PowerShell and the checkout-local target directory configured by [mise](../mise.toml). Run [quality checks](quality-standards.md) first.

## GitHub Releases

Each [release](https://github.com/guykisel/vetkit/releases) packages the default CLI with all four packs. Choose the ZIP for Windows x64, or a tar.gz for Linux x64 (glibc, built on Ubuntu 22.04), macOS Apple Silicon (`aarch64`) or macOS Intel (`x86_64`). Compare the archive's SHA-256 digest with its entry in `SHA256SUMS` before extracting. Use `Get-FileHash` on Windows, `sha256sum` on Linux or `shasum -a 256` on macOS. The builds have no publisher signature or Apple notarization.

Each archive includes a quick start, sample configuration, schema, both project licenses and third-party notices. Each platform has a CycloneDX 1.5 inventory of normal Cargo dependencies, excluding development tools, build dependencies and procedural macros. This is a dependency graph, not a byte-level inventory of linked code. The rules JSON comes from the extracted Linux executable in an isolated directory.

To rehearse, use **Actions → Release → Run workflow**. Download the `release-assets` artifact and check its contents. Manual runs never publish, even on a tag. To exercise the native packaging step locally, build the default release binary and run `mise exec -- python -B scripts/package_release.py` with Python 3.12 or newer.

### Signing a release tag

Future releases require an annotated Git tag signed with an approved Ed25519 SSH key. The repository administrator sets the Actions repository variable `VETKIT_RELEASE_SSH_KEY` to the single OpenSSH public key line, after independently confirming its fingerprint. Keep the private key on the maintainer's device or in their SSH agent. Do not upload it to GitHub Actions. Coordinate key rotation before creating the next tag.

The example below assumes the key is already loaded in an SSH agent. Replace the example public key path and version with the real values. Use a clean checkout of a commit with successful main push CI. Check the workspace version and lockfile first.

```powershell
$publicKey = (Resolve-Path ~/.ssh/vetkit-release.pub).Path
$env:VETKIT_RELEASE_SSH_KEY = (Get-Content -Raw $publicKey).Trim()
$tag = 'v0.1.1'
mise exec -- git -c gpg.format=ssh -c "user.signingkey=$publicKey" tag -s $tag -m "Vetkit $tag"
if ($LASTEXITCODE) { throw "Tag signing failed" }
$commit = mise exec -- git rev-parse HEAD
mise exec -- python -B scripts/verify_release_tag.py $tag $commit
if ($LASTEXITCODE) { throw "Tag verification failed" }
mise exec -- git push origin "refs/tags/$tag"
```

The [workflow](../.github/workflows/release.yml) checks the tag signature, name and commit before building. It refuses publication if the public key is absent, the tag object changes or main CI did not succeed for that commit. Anyone able to edit workflows or repository settings remains trusted. Tags match the stable workspace version. Add a suffix such as `-rc.1` to publish a GitHub prerelease of that version. The binary reports the underlying Cargo version. After all four archives pass smoke tests, the workflow creates a GitHub Release with generated notes and checksums. No crates are published.

### Verifying downloads

GitHub immutable releases are enabled for future publications. The original v0.1.0 predates this policy and has no signed tag or GitHub release attestation. For later releases, use a current authenticated GitHub CLI in an empty directory. Replace the example tag with the version you downloaded.

```sh
gh release verify v0.1.1 --repo guykisel/vetkit
gh release download v0.1.1 --repo guykisel/vetkit
gh release verify-asset v0.1.1 SHA256SUMS --repo guykisel/vetkit
sha256sum --check SHA256SUMS
```

You can also use `gh release verify-asset` directly on an individual downloaded archive. The post-publication job checks GitHub's signed release attestation and the downloads. If it fails, investigate before distributing the files. Publish corrections under a new version. Git tag signatures and GitHub release attestations do not provide Windows Authenticode or Apple Developer ID signatures.

When updating dependencies, review the generated notices. For crates missing license files, record upstream texts and revision-specific URLs in the [license supplements](../scripts/release-licenses.json). Packaging checks these against Cargo's recorded source revision.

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

Internal workspace dependencies declare versions and inherit the `MIT OR Apache-2.0` license identifier. Publication still needs registry availability in dependency order, verification of notices in each archive and packaged YAML sources. The embedded files are currently outside the YAML crate directory. Review `cargo package --list` through mise and verify extracted archives before announcing registry support. Track this separately from binary builds in the [roadmap](roadmap.md).
