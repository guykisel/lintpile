# Choosing the bytes for a scoped check

The [provider](../crates/vetkit-vcs/src/lib.rs) selects inputs. The [engine](../crates/vetkit-engine/src/lib.rs) controls caching and workspace context. A list of affected paths alone cannot establish the contents of a snapshot.

## Git

Vetkit already reads full staged object IDs and modes from the raw cached diff, then uses `git cat-file blob` to materialize the selected blobs for `check --staged`. It reads unchanged graph manifests from the index too. Rules and policy still come from the working tree. Staged checks currently bypass the disk cache.

[Git index entries](https://git-scm.com/docs/git-ls-files) include a path, mode, object ID and stage. The object ID identifies stored content. It omits the path, executable mode and analysis settings. An unmerged path can have several stages. [Checkout conversions](https://git-scm.com/docs/gitattributes) can change bytes even when Git considers a path clean.

**Experiment.** On Windows with Git 2.56.1, create a disposable Git repository with `core.autocrlf=false` and a `.gitattributes` entry of `*.py text eol=crlf`. Write `breakpoint()` plus CRLF to `case.py` and stage only that file. Compare `git rev-parse :case.py`, `git cat-file blob :case.py` and the original bytes. The stored blob ended in LF. Replace the working file with `pass` plus LF without staging it. The index ID stayed unchanged. Vetkit reported the breakpoint with `check --staged --format agent --no-cache` and no breakpoint with `check case.py --format agent --no-cache`.

**Proposed optimization.** Measure a single [batch object reader](https://git-scm.com/docs/git-cat-file) against the current per-blob process. Compare every blob's length and bytes, including empty and binary files. Reject missing objects and partial reads. Benchmark on many small files before changing the cache. A staged cache could reuse file diagnostics by object format and ID, mode, path, effective configuration, rules and tool identity. Keep workspace dependencies separate. Retain byte fingerprints for working files, including partially staged paths. Cache hits may still need bytes for snippets or workspace checks.

## Perforce

The current provider sends `p4 -ztag opened` for changed and staged scopes. These scopes lack Git's isolated index semantics. The provider passes the since argument directly to `p4 files` and looks for a client file field. Depot listings and client paths require explicit mapping. A bare changelist number passed to `--since` is unreliable for this purpose.

The following scopes are design proposals. Vetkit has no dedicated changelist option yet.

| Intended scope | Membership | Bytes and limitations |
| --- | --- | --- |
| Pending change in this client | [p4 opened -c](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/p4_opened.html) with a number or `default` | Resolve through [p4 where](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/p4_where.html) and read current local bytes. Edits after opening belong to this view. |
| Shelf | [p4 describe -S](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/p4_describe.html) for the selected shelf | Read shelf content in isolation. Shelves can be replaced under the same number. Record the actual bytes used. |
| Submission | [p4 files @=123](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/p4_files.html) selects files in that change. Verify submitted status since this selector also accepts shelves. | Read the selected depot revisions with [p4 print](https://help.perforce.com/helix-core/server-apps/cmdref/current/Content/CmdRef/p4_print.html). Record translation settings. |

Start with pending changes in read-only checks. Distinguish depot, client and local paths. Check active client ownership and scope mappings to the project. Handle moves and deletes as graph changes without reading removed files. Report unmapped files, missing required bytes and command failures separately from a verified empty change. Never run edit, sync, unshelve or submit to inspect a change.

Test two simultaneous changes, default membership, spaces, exclusions, moves, deletes and a newer local edit after shelving. For shelves and submissions define a base revision for unchanged manifests before claiming workspace-wide coverage. The local experiment environment lacked the Perforce CLI. Validate tagged output and path handling in a disposable client before shipping.
