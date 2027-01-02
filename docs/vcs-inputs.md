# Choosing the bytes for a scoped check

The [provider](../crates/lintpile-vcs/src/lib.rs) selects inputs. The [engine](../crates/lintpile-engine/src/lib.rs) controls caching and workspace context. A list of affected paths alone cannot establish the contents of a snapshot.

## Explicit working paths

`check` and `fix` resolve file and directory arguments from the invocation directory. [Working targets](../crates/lintpile-core/src/fs.rs) use the stored name of an ordinary project entry before applying workspace filters, selecting checks or replacing files. On a case-insensitive Windows checkout, `Assets/TOOL.py` selects the existing `Assets/tool.py` without renaming it. Selecting the same directory through `Source/../Assets` does not schedule another walk. Distinct case-sensitive names stay distinct.

Use real directories in explicit paths. Lintpile refuses intermediate directory links (including Windows junctions) rather than guessing what `link/..` means. A final symbolic link stays a link, not an edit request for its target. These checks do not protect against concurrent directory replacement. Staged Git paths come from the proposed tree, not a lookup in the checkout.

## Git

`--changed` combines index and working changes, including a staged addition deleted again on disk. `--since BASE` selects the range from the merge base of BASE and HEAD to HEAD. Both analyze **working bytes**. A deletion or move also selects the old name for related workspace checks, subject to workspace includes and excludes. For example, deleting a declared catalog can invalidate an unchanged reader even with zero files scanned. The old name alone never adds a scan or fix target. If restored, the file can supply current graph evidence or qualify separately as a working file (for example, an untracked file with `--changed`).

When a Git type change ends in a regular file (including an executable), `check --changed` and `check --since` also select it for file and workspace checks. For example, replacing a symlink with an assembly definition can introduce a cycle on an unchanged assembly. For `--changed`, the working transition follows the staged transition. A working deletion leaves only the old graph key. A type change to a symlink or gitlink does not select its target or placeholder text.

These type changes are read-only in both scopes, even with `--unsafe-fixes` or an accompanying modification. To edit a regular replacement intentionally, review it and name the file explicitly. Library callers should use `change_paths` to distinguish `type_changed` from ordinary candidates. The Git file-only query refuses a regular type change because it cannot convey that distinction.

If Git reports an unmerged path, `check --changed` checks its regular working file once, even if Git also reports it modified. This does not resolve the conflict. A selected missing, linked or non-file destination is an error. `fix --changed` (including previews) refuses the entire operation before editing if any selected path is unmerged. Resolve and stage it first. Workspace exclusions still apply. This guard concerns `--changed`, not explicit paths or an unscoped fix.

For `check --staged`, Lintpile pins HEAD, inventories its tree and applies the cached raw diff with full object IDs. Local [replacement refs](https://git-scm.com/docs/git-replace) cannot substitute a different base tree, policy or blob for the stored objects. An unborn branch starts empty. A move is a deletion plus an addition, preserving both spellings. Deleted manifests can invalidate unchanged callers. Each enabled graph expands independently from selected changes, including deletions. An unchanged companion shared by two graphs does not activate the second graph. Project policy inputs are resolved separately. Lintpile reads selected blobs and graph inputs into a temporary directory. Workspace includes and excludes apply when selecting graph inputs from the proposed tree. Neither a copied `.ignore` nor ignore files above the temporary directory can filter those inputs a second time. Multi-file copies stream raw blobs through `git cat-file --batch` in request order. Single complete files redirect `git cat-file blob` directly. Unmerged entries and unsupported selected modes fail the check. This includes added or updated submodule references (gitlinks), even when Git normally hides them from diffs. Staged checks do not scan the child checkout. Git LFS pointers are checked as stored, without fetching payloads. Staged checks bypass the disk cache and refuse fixes.

Selecting a `.uasset` or `.umap` under `Content/` with Unreal package cycle checks enabled brings unchanged packages into the graph, not the file count. Plugin descriptors and [configured editor registrations](benchmarking.md#supply-editor-registrations-for-explicit-plugins) supply mount context but do not trigger package scans on their own. Each cycle lists other group members as related locations, including those outside the displayed witness. Unavailable import tables make the inventory incomplete. For unchanged packages the staged snapshot stores at most `uasset_max_header_read_bytes` per file unless another active graph needs more. Git still streams the whole blob: the batch reader drains the rest without writing it to the snapshot. Selected files remain complete.

Lintpile discovers `lintpile.toml` from the proposed inventory, from the invocation directory up to the repository root. It resolves inherited TOML, project-relative YAML rule directories, configured baselines and project target descriptors from the same inventory. Stage an untracked project policy or pass `--config` to use a working-tree configuration and its associated inputs. The same override applies to `LINTPILE_CONFIG`. Explicit baseline and rule arguments and environment rule directories are external inputs. Keep automatic rule and baseline paths within the project. With no proposed configuration, defaults apply at the invocation directory.

For state keys and identifiers, only namespaces containing an originally selected path require companions. This includes filtered-in deletions for VCS changes. If a quest and a badge share a script, selecting that script activates both. Selecting a quest-only script does not activate the badge just because the quest also needs the shared script. This applies to explicit paths too. A full scan still checks all enabled namespaces.

A complete inventory identifies available paths. A scoped check still analyzes selected files and related manifests. It does not run every rule over every unchanged file.

[Git index entries](https://git-scm.com/docs/git-ls-files) include a path, mode, object ID and stage. The object ID identifies stored content. It omits the path, executable mode and analysis settings. An unmerged path can have several stages. [Checkout conversions](https://git-scm.com/docs/gitattributes) can change bytes even when Git considers a path clean.

**Experiment.** On Windows with Git 2.56.1, create a disposable Git repository with `core.autocrlf=false` and a `.gitattributes` entry of `*.py text eol=crlf`. Write `breakpoint()` plus CRLF to `case.py` and stage only that file. Compare `git rev-parse :case.py`, `git cat-file blob :case.py` and the original bytes. The stored blob ended in LF. Replace the working file with `pass` plus LF without staging it. The index ID stayed unchanged. Lintpile reported the breakpoint with `check --staged --format agent --no-cache` and no breakpoint with `check case.py --format agent --no-cache`.

### Symlinks replaced by path text

`files/lost-symlink` warns when a Git symlink (`120000`) becomes a regular file (`100644` or `100755`) at the same path with the same blob ID. Git stores the target path in the link blob, so the staged file contains the path itself. The check never follows the link and offers no fix. Review whether the change was intentional.

A checkout with `core.symlinks=false` is not itself a staged type change. A different blob (including an added newline), a move to a new path or a byte-only manifest without mode evidence does not qualify. This is separate from checking whether a working symlink resolves.

### PNG assets and Git text conversion

`files/git-text-png` warns on `check --staged` when versioned attributes force text conversion for a `.png` or `.apng` file with a PNG signature and first `IHDR` chunk header. A fresh add can strip the signature's carriage return. Explicit `eol=crlf` can also insert a byte on export of an unchanged blob. An already LF-normalized signature is reported as malformed, not proof that Git caused it. Restore the original binary and set `-text` for affected assets before re-staging. There is no autofix.

The check includes in-scope unchanged assets when staging or deleting an ancestor `.gitattributes` changes their effective conversion. Only unchanged assets subject to conversion under the proposed policy need their previous attributes evaluated. These context reads do not add files to the ordinary scan count. Lintpile uses `git check-attr` in an isolated, case-sensitive tree containing only the relevant versioned attributes, not checkout edits, local or global overrides. It reads raw Git blobs, never exports assets or runs conversion drivers. Missing input or an attribute evaluation warning fails the check rather than proving safety.

The rule targets `text` and implicit text from `eol` when `text` and the legacy `crlf` attribute are unspecified. It does not predict local Git settings, `text=auto`, custom filters or working-tree encodings, validate entire images, or fetch LFS payloads. A pointer or a text example with a `.png` suffix is not a PNG signature. Other VCS providers and offline manifests do not supply Git conversion evidence.

### Git LFS pointer agreement

Enable the experimental `files/git-lfs-pointer` review on `check --staged` in the **staged** `lintpile.toml`:

```toml
[rules]
"files/git-lfs-pointer" = "info"
```

For each changed in-scope regular file, compare the raw index blob with the versioned `filter` attribute. Also review unchanged files when an ancestor `.gitattributes` edit adds or removes `filter=lfs` for that path. A different setting for `text` alone does not retrigger an existing mismatch. Git evaluates the same isolated attributes as for PNG conversion. Neither a checkout edit nor `.git/info/attributes` changes this policy.

- A nonempty blob under `filter=lfs` that is not a **basic** Git LFS v1 pointer may be a full asset staged without its clean filter. Check exclusions, extended pointers and intentional exceptions before re-staging. Empty files are expected to remain empty.
- A complete basic pointer without `filter=lfs` may leave consumers with pointer text. Check for an intentional fixture, another filter or a separate materialization step before changing attributes. Use workspace exclusions for out-of-scope paths.

The [basic pointer reader](../crates/lintpile-formats/src/delivery.rs) accepts only the canonical three-line representation with a positive size. A blob of 1,024 bytes or more cannot match. For unchanged objects needed only for this comparison, Git can report size without streaming large payloads. Attribute warnings and missing required Git objects fail the check. No Git LFS installation, filter execution, downloads or automatic edits are involved. Use Git LFS tooling for broader pointer validation. Neither agreement nor disagreement establishes actual export behavior, object availability or digest integrity. The files pack keeps this advisory and off by default because intentional exceptions and frequency vary by project.

### Staged object reads

**Git request streams.** The [request writer](../crates/lintpile-vcs/src/submission/input.rs) sends newline-separated object IDs to `cat-file --batch` and NUL-separated paths to `check-attr --stdin`. It writes concurrently while Lintpile reads the response so neither stream needs to fit in a pipe buffer. These requests need no temporary input files. Snapshot extraction and isolated attribute evaluation still need writable temporary directories. A failed request or response stops the check.

**Object identity.** The [batch reader](https://git-scm.com/docs/git-cat-file) sends only full object IDs, not paths. It checks the returned ID, type, size and record boundary before accepting the snapshot. Two paths with the same blob still get separate files and modes. Snapshot extraction asks Git not to fetch missing blobs lazily. Missing objects and incomplete responses fail the check rather than falling back to working files. A staged cache could reuse file diagnostics by object format and ID, mode, path, effective configuration, rules and tool identity. Keep workspace dependencies separate. Retain byte fingerprints for working files, including partially staged paths. Cache hits may still need bytes for snippets or workspace checks.

## Perforce

`--changed` and `--staged` both use `p4 -ztag fstat -Ro` to select opened files in this client. Both read current local bytes, including edits made after opening a file.

`--since N` (also `--since @N`) requires a visible submitted changelist. Lintpile checks the exact number with `p4 changes -s submitted`. Use `0` to start before the first submission. Pending, unknown and inaccessible bases are errors.

Lintpile asks `p4 -ztag fstat` for local paths and head actions from change N + 1 through head under the provider root in the current client view. View exclusions are outside the scan. Deletes and move sources are skipped. A missing mapped file, including a move destination, fails the scan even if other files are present. A valid range with no matching files succeeds. The files are read from the local workspace, so sync first if you need head content.

Use `lintpile check --changelist default` or `lintpile check --changelist 123` to check just one pending changelist. Use `--vcs perforce` if automatic detection chooses another provider. Do not combine this option with explicit paths, other VCS scopes or `fix`.

For a number, Lintpile verifies that the exact change is pending in the active client before accepting an empty result. It filters [p4 fstat -Ro](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/p4_fstat.html) by change under the provider root in the client view. It skips deletes and move sources and requires every returned live path to exist. Workspace includes and excludes still apply. This selects **local files**, including edits after shelving. An empty selection does not verify a shelf, a final submit form or an atomic snapshot.

The following scopes are design proposals.

| Intended scope | Membership | Bytes and limitations |
| --- | --- | --- |
| Shelf | [p4 describe -S](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/p4_describe.html) for the selected shelf | Read shelf content in isolation. Shelves can be replaced under the same number. Record the actual bytes used. |
| Submission | [p4 files @=123](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/p4_files.html) selects files in that change. Verify submitted status since this selector also accepts shelves. | Read the selected depot revisions with [p4 print](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/p4_print.html). Record translation settings. |

Distinguish depot, client and local paths. Check active client ownership and scope mappings to the project. Handle moves and deletes as graph changes without reading removed files. Report unmapped files, missing required bytes and command failures separately from a verified empty change. Never run edit, sync, unshelve or submit to inspect a change.

Test two simultaneous changes, default membership, spaces, exclusions, moves, deletes and a newer local edit after shelving. For shelves and submissions define a base revision for unchanged manifests before claiming workspace-wide coverage. Validate tagged output and path handling in a disposable client before shipping.

## Lore

The wrapper contract for `status --short` is one status token (`A`, `M`, `?`, `??` or `D`), a separator and a workspace-relative path. Deletions are omitted. `diff --name-only` emits one entire path per line. Spaces and Unicode within names are preserved. Unrecognized statuses are errors. Both staged and changed checks read local files. After workspace filtering, `A`, `M`, `?` and `??` must each name a regular local file. Report untracked files individually, not a directory. Missing files and paths through links stop the operation before any checkout or edit. A `D` record does not select retained bytes. Name-only history cannot distinguish a missing edit from a deletion, so this requirement does not apply to `--since`. Live studio wrapper compatibility remains unverified.

## Offline manifests

The [submission API](../crates/lintpile-vcs/src/submission.rs) distinguishes exact input, a local selection and an unsupported staged comparison. Git supplies exact input. Perforce and Lore supply local paths and refuse requests for exact submissions. A plain filesystem supports full scans and rejects historical comparisons.

An embedding application can pass two complete, trusted maps of relative paths to bytes to `Submission::from_manifests`. Use `config` to resolve proposed TOML and pass the same submission in `RunOptions::submission` with staged scope. The caller supplies its linter setup. This API accepts in-memory inventories. It has no CLI file format. Exporters must reject incomplete exports before construction because omission means absence. An empty byte vector represents an existing empty file. A failed blob read is an error.

Base and proposed IDs fingerprint ordered inventory entries. Git entries include path, mode and object ID. Offline entries include path and a content digest. Compare IDs within one representation. External policy inputs, tool versions and rule versions require separate records.
