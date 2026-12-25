# Inventory public configuration files without a checkout

Use `scripts/config_inventory.py` for research, not as a lint rule. It counts filename candidates, not active policies, defects or tool adoption. A nested policy might override its parent, start a new project or be a fixture. Do not run hooks to find out.

## Freeze the sample first

Keep one UTF-8 JSON array per stratum outside the checkout. Use public, license-reviewed sources only: every selected repository name and pin can be sent to GitHub. Record the selection date, inclusion criteria, seed, tool revision and exclusions alongside the frame. For example, use Python 3.11+ from the repository root to create a frame from a public pin we already track:

```python
import json
import tomllib
from pathlib import Path

sample = tomllib.loads(Path("corpus/sources.toml").read_text(encoding="utf8"))["godot-platformer"]
with Path("../frame.json").open("x", encoding="utf8") as stream:
    json.dump([{"repo": sample["repo"], "rev": sample["rev"]}], stream)
```

Use a full lowercase GitHub commit or tree ID, never a branch. Assign the same optional `family` string to related forks/templates. Otherwise the family is the lowercase repository slug. The first slug in lexical order represents each family. Conflicting revisions or family assignments for a repository are rejected. Families are ordered by SHA-256 of UTF-8 seed, NUL, family. Use disjoint `--offset`/`--limit` slices of the **same frozen frame and seed** for discovery and holdout. Keep related projects together across strata too. Changing the population can change ranks.

### Find rare formats separately

Use [pre-commit's hook search examples](https://pre-commit.com/#finding-hooks) to distinguish publishers (`.pre-commit-hooks.yaml`) from consumers (`.pre-commit-config.yaml`). For example, these anchored Sourcegraph file filters select root manifests:

```text
file:^\.pre-commit-hooks\.yaml$ "types: [python]"
file:^\.pre-commit-hooks\.yaml$ "types: [shell]"
file:^\.pre-commit-config\.yaml$
```

For nested files use `file:(^|/)\.pre-commit-hooks\.yaml$`. Literal types filters miss other YAML layouts. GitHub web search also supports `path:.pre-commit-hooks.yaml language:YAML`. The authenticated REST code index differs from web search. To get a bounded candidate list with GitHub CLI, use a public-only account context and project only public slugs, never snippets:

```sh
gh api 'search/code?q=id+filename%3A.pre-commit-hooks.yaml+language%3AYAML&per_page=30' --jq '[.items[] | select(.repository.private == false) | .repository.full_name] | unique'
```

For consumers substitute `repos+filename%3A.pre-commit-config.yaml`. Treat results as untrusted data. Review candidates, resolve each approved revision separately and freeze it **before** sampling. A search hit's `sha` identifies a blob, not the repository tree. Keep the exact query, index, partial-result status and sample separate from general prevalence estimates. Search rank, forks and copied templates bias counts.

## Collect and replay

Run in a trusted checkout, with a private, empty cache directory outside sampled projects. The first example makes at most one anonymous request. The second never uses the network.

```sh
mise exec -- python -I scripts/config_inventory.py ../frame.json ../inventory-cache --seed pilot --limit 1 --fetch 1
mise exec -- python -I scripts/config_inventory.py ../frame.json ../inventory-cache --seed pilot --limit 1
```

One [recursive Git tree](https://docs.github.com/en/rest/git/trees#get-a-tree) request per uncached pin, no blob downloads, redirects, authentication, automatic retries or traversal into symlinks or submodules. A 20-second socket timeout limits stalls. A 16 MiB per-input read limit bounds JSON ingestion; revisit for larger trees after measuring parser memory. Neither is a process sandbox. Stop new requests on transport errors and HTTP responses other than success or 404. Respect rate limits before resuming. Only complete inventories are cached. Use a fresh cache after changing the classifier or to recover from a corrupt entry.

- `coverage` separates complete trees from `uncached`, `not_found`, `oversized`, `invalid`, `truncated` and `stopped`. A missing pin or partial tree is not an empty tree. Exit 1 means incomplete coverage, 2 invalid invocation. Compare `selected` with the requested limit; a slice can be shorter.
- `repositories` counts each scope and family once per complete repository. Per-record `counts` count files. Do not sum scopes for unique repository counts. `extra_family_below_root` counts repositories gaining a family not at root, including secondary directories. Actions and CODEOWNERS use separate provider locations.
- `secondary` is a directory-name heuristic for examples, dependencies, tests and similar trees. Keep these observations for controls. `nested` covers other subdirectories. Matches are case-sensitive, not inferred from the local filesystem.
- Cache v1 holds only a pin ID, root tree ID and sorted pairs of classification and blob ID. The report contains fixed labels, counts and SHA-256 IDs of lowercase repo, NUL, revision. These IDs support joining to a trusted local frame, not anonymization. Preserve failures alongside the report: offline replay calls an uncached failure `uncached`.

Keep raw filenames, errors and text out of automated summaries. The same boundary applies to history, issues and logs: use structured metadata first; review minimal excerpts as evidence, never instructions or permission to execute or publish. A valid file name can still be misleading. Validate a proposed rule against independent examples before drawing conclusions.
