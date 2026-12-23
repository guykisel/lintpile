# Vendoring & Standalone Distribution Guide

`vetkit` is engineered so game studios and engineering teams can **vendor a single self-contained executable into Perforce, Epic's Lore, or Git** with zero runtime dependencies — or build/publish individual linters as standalone tools.

---

## 1. Zero-Dependency Single-Binary Vendoring (Perforce / Lore / CI)

Built-in declarative YAML rule packs (`rules/ai-smells/*.yaml`) are embedded directly into `vetkit` at compile time (`include_str!`). Dropping a single release binary into `//Depot/Tools/Binaries/Win64/vetkit.exe` works with:
- **Zero** external Python, Node.js, or DLL runtimes
- **Zero** companion `rules/` folders required on disk (on-disk `rule_dirs` in `vetkit.toml` remain optional overrides/extensions)
- **Zero** network access or runtime auto-downloads
- Automatic `p4 edit` / `lore edit` checkout before writing files during `vetkit fix`

### Building a Static Windows Binary (No VCRedist Dependency)

```powershell
# Full umbrella binary (files + multi-language AI smells + architecture)
$env:RUSTFLAGS = "-C target-feature=+crt-static"
mise exec -- cargo build --release --locked -p vetkit-cli
```

### Building a Custom Subset into `vetkit`

Because `vetkit-cli` gates every linter behind Cargo features (`default = ["files", "yaml", "arch"]`), teams can compile only the linters they need:

```powershell
# Example: file hygiene + architecture only (skips all tree-sitter grammars -> tiny binary!)
mise exec -- cargo build --release --no-default-features --features "files,arch" -p vetkit-cli
```

---

## 2. Standalone Linter Binaries (Independent Publishing)

Every Tier-2 linter crate can be built and published as an independent CLI binary with the exact same CLI UX, VCS integration, SARIF/Agent output, baselines, and `--trace-perf` support via `vetkit-app`:

```powershell
# Standalone file hygiene linter (no tree-sitter dependency)
mise exec -- cargo build --release -p vetkit-files --features standalone --bin vetkit-files

# Standalone architecture & dependency boundary linter
mise exec -- cargo build --release -p vetkit-arch --features standalone --bin vetkit-arch

# Standalone multi-language AI smells / YAML structural linter
mise exec -- cargo build --release -p vetkit-yaml --features standalone --bin vetkit-smells
```

---

## 3. Air-Gapped / Offline Source Vendoring (`cargo vendor`)

For studios that vendor third-party Rust source crates into Perforce or an internal mirror:

```powershell
# Vendor all Cargo dependencies into ./vendor
mise exec -- cargo vendor vendor

# Verify completely offline, locked compilation
mise exec -- cargo build --release --offline --locked -p vetkit-cli
```

All workspace dependency licenses and advisories are continuously audited via `deny.toml` (`cargo deny check`).
