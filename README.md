# vetkit

**vetkit** is a generic, extensible static analysis and linting framework written in Rust, designed as a monorepo for both the shared execution engine and first-party linters (native Rust rule packs + declarative YAML structural rules).

## Architecture

```text
vetkit/
├── Cargo.toml                  # Rust workspace + strict clippy lints
├── mise.toml                   # Pinned toolchain & dev tasks (rust, ast-grep, pre-commit, nextest, insta, deny, hk)
├── vetkit.toml                 # Workspace configuration (dogfooded on this repo)
├── schemas/                    # Generated JSON Schemas for IDE autocompletion
├── rules/                      # Tier 1: Declarative YAML structural rule sets (ast-grep / tree-sitter)
│   └── ai-smells/
└── crates/
    ├── vetkit-core/            # Diagnostics, spans, Fix/Hint model, Linter trait, config, suppressions, baselines
    ├── vetkit-vcs/             # Pluggable VcsProvider (Git, Perforce, Epic's Lore, Filesystem)
    ├── vetkit-output/          # Terminal snippets, OASIS SARIF 2.1.0, JSON, GitHub Actions annotations
    ├── vetkit-telemetry/       # Per-linter timing, tracing, optional JSONL sink
    ├── vetkit-engine/          # Parallel discovery & execution, suppression/baseline filtering, conflict-free autofixer
    ├── vetkit-files/           # Tier 2: Native file hygiene linter (BOM, UTF-8, LF/CRLF, paths, case collisions)
    ├── vetkit-yaml/            # Tier 1 engine: ast-grep + tree-sitter YAML rules with vetkit hints & fix safety
    └── vetkit-cli/             # Unified `vetkit` CLI (local, pre-commit, CI)
```

### Hybrid Rule Model

1. **Tier 1 — Declarative YAML Rules (`rules/`, `vetkit-yaml`)**: Powered by `ast-grep-core` + `ast-grep-config` + `tree-sitter`. Supports structural AST matching (`pattern`, `kind`, `all`/`any`/`not`, `inside`/`has`/`follows`), metavariables, syntax-aware `fix` templates, and `vetkit:` metadata (`safety: safe|unsafe`, `tags`, structured `hint`s).
2. **Tier 2 — Native Rust Rule Packs (`crates/vetkit-*`)**: Implement `vetkit_core::Linter` for rules requiring byte/binary parsing, custom dialects, or cross-file graphs (file hygiene, Unreal INI, BuildGraph XML DAGs, `.uasset`/`.umap` headers, SCIP architecture graphs, Unreal incremental-cook analysis).

## Dev Setup

Toolchain versions are managed via [`mise`](https://mise.jdx.dev/):

```powershell
mise trust
mise install
```

Common tasks:

```powershell
mise run check     # cargo check --workspace --all-targets
mise run test      # cargo nextest run --workspace
mise run lint      # cargo fmt + clippy + cargo deny
mise run vet       # dogfood vetkit against this repository
mise run schema    # regenerate schemas/vetkit.config.schema.json
```

## CLI Usage

```powershell
# Check the workspace (human terminal output)
vetkit check

# Check only modified files via Git / Perforce / Lore
vetkit check --changed
vetkit check --staged
vetkit check --since main

# Emit SARIF 2.1.0 for CI / VS Code SARIF Viewer
vetkit check --format sarif --output results.sarif

# Apply safe autofixes (calls `p4 edit` / `lore edit` automatically when under P4/Lore)
vetkit fix --dry-run
vetkit fix
vetkit fix --unsafe-fixes

# Baselines for incremental adoption on legacy repositories
vetkit check --write-baseline .vetkit-baseline.json
vetkit check --baseline .vetkit-baseline.json

# Inspect all registered native + YAML rules
vetkit rules
```

## Planned Linter Roadmap

- [x] `vetkit-files` — BOM, UTF-8 encoding, line endings, final newline, trailing whitespace, hardcoded absolute paths, cross-platform paths & case-collision detection
- [x] `vetkit-yaml` — Declarative `ast-grep` / `tree-sitter` structural rules (starter AI code smells)
- [ ] `vetkit-unreal-ini` — Span-preserving Unreal-dialect INI parser (`+`, `-`, `.`, `!`, config layer hierarchy)
- [ ] `vetkit-buildgraph` — Unreal BuildGraph XML semantic DAG & tag validator (`roxmltree`)
- [ ] `vetkit-arch` — Cross-file module boundary & dependency graph linter (tree-sitter + `scip` + `petgraph`)
- [ ] `vetkit-unreal-cpp` — Unreal plugin & incremental-cook safety checks
- [ ] `vetkit-unreal-asset` — Pure-Rust `.uasset`/`.umap` static package & cook-readiness analyzer
- [ ] AngelScript `tree-sitter` grammar integration for YAML structural rules
