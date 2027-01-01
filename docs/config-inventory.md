# Inventory public configuration files without a checkout

Use `scripts/config_inventory.py` for research, not as a lint rule. It counts filename candidates, not active policies, defects or tool adoption. A nested policy might override its parent, start a new project or be a fixture. Do not run hooks to find out.

## Freeze the sample first

Keep one UTF-8 JSON array per stratum outside the checkout. Use public, license-reviewed sources only: every selected repository name and pin can be sent to GitHub. Record the selection date, inclusion criteria, seed, tool revision and exclusions alongside the frame. For example, use Python 3.11+ from the repository root to create a frame from a public pin we already track:

```python
import json
import tomllib
from pathlib import Path

sample = tomllib.loads(Path("corpus/sources.toml").read_text(encoding="utf8"))["godot-platformer-uids"]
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

## Count hook shapes offline

After reviewing a public pin, obtain **only** the matching regular blob from the tree, with a size limit. Check the returned object ID, size and bytes against the pin. Keep provenance (pin, blob ID, role, collector version and outcome) separately; a filename match alone does not prove the format. Do not follow hook URLs. Acquisition, credentials and raw samples do not belong in the analysis process.

`scripts/hook_facts.py` reads **one document from stdin**, not paths or commands. Choose `publisher` for `.pre-commit-hooks.yaml` (a list of definitions), `consumer` for `.pre-commit-config.yaml` (a `repos` mapping with references and local definitions). For a trusted synthetic control, after `mise run check-python` provisions the locked developer environment:

```sh
echo '- {id: demo, language: python, entry: check, types_or: [python, shell]}' | mise exec -- uv run --offline --locked python -I -B scripts/hook_facts.py publisher
```

For untrusted batches, provision first and invoke that environment's Python directly in an isolated offline worker. Feed bytes, not shell substitutions. Clear credentials, disable network, use a disposable working directory and impose worker memory and time limits. Discard stderr and reject unexpected output, timeout or crashes as incomplete. `-I -B` avoids importing from the sample and writing bytecode; it is **not** a sandbox. See the [research boundary](research-workflow.md#handle-external-evidence-as-data).

- Exit 0 and `complete` mean a supported shape, **not** validation by pre-commit. `published`, `local`, `meta` and `remote` count hook declarations, not actual executions. Selector fields count explicit occurrences on hooks, not inherited defaults. `types` requires all listed types; `types_or` accepts any. Count either to discover candidate hooks, not to claim a file matches. Language describes the hook environment, not the input language.
- A small fixed vocabulary identifies common entry commands and direct `-c` launchers using shell-like tokenization. Unknown commands and languages become `other`. Wrapped commands, aliases and extra arguments are not resolved. Never infer effective behavior or uniqueness from the `other` count.
- Exit 1 with `unsupported`, `failed` (unexpected error) or `limit` means no counts for **any** part of the document. The reader uses PyYAML's pure Python event parser, not object construction. It rejects duplicate keys, merge keys, anchors, aliases, explicit tags, multiple documents and non-UTF-8 input. To bound work on small manifests it caps input at 128 KiB, events at 8,192, nesting at 16 and entry length at 4,096 characters. Revisit limits against measured misses rather than silently truncating.

### Discovery control

A targeted first-page GitHub REST trial of the two query shapes above (100 results per role, public license-filtered pins, one per owner and exact blob per role) retained 79 publishers and 72 consumers. One publisher candidate was a mapping, not a list. Of 78 readable publishers, 11 contained the literal `types: [python]`, 12 declared Python under `types`, and eight more under `types_or`. Three declared shell under `types`. Of 72 consumers, 22 had local hooks and five had direct `bash -c` entries. These are discovery signals, not prevalence, active tool adoption or defect counts. Search results change; rerun with a new frozen frame, not as a CI expectation.
