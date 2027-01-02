# Helping developers find the right implementation

Review the code's behavior without guessing anyone's primary language or whether an agent wrote it. Explain the local convention, the reason and the conditions under which a replacement is valid.

## Working example

Run the isolated [sample configuration](../examples/idioms/lintpile.toml) from this checkout with a workspace build of Lintpile.

```sh
lintpile --config examples/idioms/lintpile.toml test-rules tests
lintpile --config examples/idioms/lintpile.toml check --no-cache --format agent
```

Expect 11 passing assertions and three intentional findings. For another project, copy only the desired rules into a configured rule directory. Adapt the studio example to an actual available helper and its import path before enabling it. These checks are opt-in with no automatic edits.

| Example | Reason to care | Limits |
|---|---|---|
| [C# rethrow](../examples/idioms/idiom-rules/csharp.yaml) | Throwing the caught exception explicitly loses stack context. A bare throw preserves it | Narrow try/catch pattern. Defer to [CA2200](https://learn.microsoft.com/en-us/dotnet/fundamentals/code-analysis/quality-rules/ca2200) where available. Avoid duplicate feedback |
| [Python indexed copy](../examples/idioms/idiom-rules/python.yaml) | For ordinary distinct lists, [extend](https://docs.python.org/3/tutorial/datastructures.html) expresses the operation directly | The source and destination may alias. Iteration, indexing, side effects and the final loop variable can differ. The sample skips extra body statements and offset indexing |
| [Unity sidecar path](../examples/idioms/asset_paths.py) | The local helper keeps the original extension, so rock.png becomes rock.png.meta | Matches one spelling of a Python path construction. The helper recommendation is manually curated. The sample assumes a local asset file |

The existing [C#](../crates/lintpile-smells/src/patterns/csharp-smells.yaml) and [Python](../crates/lintpile-smells/src/patterns/python-smells.yaml) packs also cover repeated lookups. Review edge cases such as a present dictionary key with a null value. A successful lookup and a non-null value are distinct conditions.

## What the current clone check finds

With default settings and caching off, I compared two synthetic Python files containing the same seven conditional loops in differently named functions. The full workspace reported one `smells/duplicate-code-clone` hint. Selecting just the new file returned none. The first match was in the file named new.py. Scan order cannot establish which code came first.

The [detector](../crates/lintpile-smells/src/clones.rs) normalizes identifiers and numbers. It indexes selected UTF-8 sources up to 512 KiB, uses 75-token shingles by default and requires three control-flow keywords per eligible shingle. It reports at most one candidate per file pair. Small helpers, straight-line transformations and independently implemented algorithms can all escape it. A fingerprint match alone cannot establish interchangeable behavior.

## Find a repeated decision

Search for the operation, not just a repeated string. For example, before the
[Markdown change](https://github.com/guykisel/lintpile/issues/1553), this query
found three checks in two packs at `1d9c435`:

```sh
mise exec -- ast-grep run -l rust -p '$F.extension().is_some_and(|$E| $E.eq_ignore_ascii_case("md"))' crates
```

The repeated `$E` matters: a closure comparing another value is not the same
check. The query misses extension tables and a separate check that already
accepted `markdown` too. Search both spellings, then hold the bytes fixed and
vary the filename. Compare source coverage and actual findings, not just the
parser chosen. A two-space line break must survive in `guide.markdown` but
`guide.markdown.txt` should still get the whitespace proposal.

When the consumers agree, put the fact on a type they already use. Here the
[file and smells checks](architecture.md#capability-inventory) can ask
`ctx.is_markdown()`. Keep the response local: skip whitespace advice but still
report a machine path. The [project check](../crates/lintpile-cli/rules/project/markdown-extension.yaml)
points at the replacement in those packs. It does not infer Rust types or ban
extension checks in general.

For a counterexample, compare how the [cook list](../crates/lintpile-unreal/src/cook_list.rs)
and [saved package reader](../crates/lintpile-unreal/src/uasset/registry.rs)
split a mount from its path. They agree on `/Game/A`, but only the saved name
can contain `+` in `/Game/A+B`. A common split does not justify a common
validator. Keep a distinguishing input before recommending a replacement.

## Proposed discovery before editing

See [search cost measurements](change-risks-and-search.md#does-discovery-need-a-persistent-index) before choosing a storage model.

1. **Ask by task and context.** For example, “find a Unity sidecar path helper callable from my Python build step on Linux.” Search names, split identifiers, aliases, documentation, example calls and tests. Start with local lexical retrieval. Compare [symbol search](https://docs.github.com/en/search-github/github-code-search/understanding-github-code-search-syntax) and the natural-language retrieval task in [CodeSearchNet](https://arxiv.org/abs/1909.09436).
2. **Check accessibility.** Resolve visibility, dependency direction, supported platforms, runtime and public entry points. A C# editor-only helper can be a useful reference for a Python worker. Suggest it as directly callable only through an available binding or command. Never encourage a forbidden dependency to remove duplication.
3. **Show evidence.** Return up to three candidates with qualified symbol, location, example caller, relevant test, caveats and why each matched. Distinguish callable, reference only and unknown. Allow no result. Keep private indexes local. Offer the same evidence in human and agent output.
4. **Review changes.** Compare changed functions to an inventory of unchanged files for the exact revision plus workspace edits. Invalidate deleted symbols and stale target data. Confirm candidate spans, check meaningful constants, ignore generated code by policy and avoid recommending cross-layer consolidation of intentionally independent implementations.
5. **Evaluate.** Replay known reimplementations against the earlier snapshot, excluding the later implementation and its tests. Include cases with no usable helper. Measure top-three usable hits, incorrect recommendations, correct abstentions, cold indexing cost and warm query latency. Compare plain text search first. Add embeddings only if they uncover enough additional usable results.

Recommendation only. A test oracle, cross-platform fallback or independent compatibility implementation may need to remain separate even when two functions currently agree.
