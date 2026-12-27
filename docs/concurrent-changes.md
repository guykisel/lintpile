# Verifying changes that land together

Three contributors each add one Unity assembly reference. Every pair of edits
merges and passes. Together they introduce a cycle. A fourth contributor adds
an unrelated reference and gets a clean report on that last edit.

[What changed between checks?](architecture-checks.md#checking-a-stack-of-assembly-changes)
The last check asked a narrower question. To accept the whole change, one
owner needs to know what was combined and verify that result.

## Choose work by outcome

Start with a failure a contributor can reproduce and the result a user needs.
A substantial outcome can span several small PRs. Keep fixes that one person
can implement and verify easily with that person.

For a larger change, give one lead responsibility for the interface, review
and integrated result. Split out work only when someone else can independently
answer a question, challenge an assumption or own a separate implementation.
This applies to people and coding agents. It doesn't require an agent, a new
service or permission to delegate.

For example, [a proposed dependency check](https://github.com/guykisel/lintpile/issues/697)
asks whether Runtime still directly references Foundation after a migration.
A clean cycle check can't establish that. A short note on the existing issue
could say:

> I'll own the direct-edge decision and combine the results. Starting from
> the reviewed base, try Unity and Unreal fixtures separately. Include a
> direct reference, a path only through Bridge and an unavailable manifest.
> Report which inputs the reader can establish. Leave the shared graph API
> alone until we compare the cases.

Name the actual base commit and any dependency on another change. Agree on
who updates shared code before editing. An indirect path doesn't satisfy the
requirement. Missing evidence doesn't establish a violation. Share a helper
only if both readers can supply the facts it needs. Otherwise keep the
differences visible and [share the tests or examples](principles.md#make-the-next-check-easier-to-build).

## Choose the integration order

- **Independent changes:** use separate branches and clean worktrees with
  separate build outputs. Run repository tasks from the intended checkout.
  Worktrees share Git state; they aren't security boundaries.
- **A real dependency:** stack the consumer above its producer. Review the
  contract before building more layers on it. Keep unrelated work outside
  the stack. If changes depend on each other in both directions, extract a
  compatible first step or review them together.
- **A shared interface:** agree on one writer. Others can prepare fixtures
  or review consumers. Don't lock an entire file merely because two changes
  touch it: [five historical registration pairs](https://github.com/guykisel/lintpile/issues/732#issuecomment-8110455640)
  merged cleanly in replay. Reconsider placement if the same insertion
  point repeatedly causes rework.

Before handing off, identify the head commit, what changed, the checks run
and remaining uncertainty. Stop writing before someone else updates the
branch. After a pause, confirm ownership and current revisions again.

## Check the combined result

1. Confirm the starting base, intended heads and their order. A missing head
   is not an agreed removal. Stop if a dependency or review is unresolved.
2. For two trusted local commits, Git can try a textual merge without
   changing the working tree or branch:
   `git merge-tree --write-tree --no-messages LEFT_SHA RIGHT_SHA`.
   This writes Git objects. Exit 0 means a clean merge, 1 means conflicts;
   other errors leave the answer unknown. It doesn't check uncommitted
   work, compile the result or test the whole stack.
3. On the **actual combined checkout**, run `mise run quick` and both
   contributors' focused checks. For example, one branch renames
   `assets::load_texture` while another adds a test calling the old name.
   A library-only build can pass. The [all-targets check](../mise.toml)
   includes the test caller. A call to `other::load_texture` should still
   work. Check behavior too: compilation alone can't catch a changed default.
4. Recheck affected results after a parent rewrite, removal, reorder or
   base change. Record the selection base as well as the resulting tree for
   a scoped check. Keep `mise run verify`, applicable specialized checks,
   review and required CI. Never execute untrusted PR code as a preview.
5. Use [one reviewed PR at a time](#finishing-one-reviewed-pull-request).
   Recheck the intended issue closures on GitHub after retargeting or editing
   a PR. [Links can change without a new commit](https://github.com/guykisel/lintpile/issues/738).
   Confirm the actual merge, checks and issue outcomes before moving on.

## When to change the workflow

Prefer an existing issue note over a coordination service. A
[small comparison on one Python library](https://github.com/naw103/foremerge/blob/0267e6b2f3df8bc8279d32d96222d7572a1851d8/docs/benchmark-results.md)
found few broken merges with either explicit handoffs or a dedicated tool.
It didn't measure time saved. [Compare with solo delivery](https://github.com/guykisel/lintpile/issues/744)
on similar tasks, including rework and review time.

| Recurring problem | Smallest comparison worth trying |
| --- | --- |
| Moves obscure a logic change | Compare a one-off [Difftastic view](https://difftastic.wilfred.me.uk/git.html) with the raw diff. Check the changed operator, whitespace and file modes. |
| Independent insertions conflict | Try [Mergiraf](https://mergiraf.org/conflicts.html) on disposable copies. Verify exact registrations and attributes. Include an order-sensitive example that requires review. |
| Editing a parent repeatedly disrupts descendants | Compare [Jujutsu workspaces](https://docs.jj-vcs.dev/latest/working-copy/) with the existing Git stack in a separate clone. Verify pending edits, exported commits and recovery after interruption. |
| Green checks arrive too late | Measure [local feedback](https://github.com/guykisel/lintpile/issues/578) separately from [the last required CI job](https://github.com/guykisel/lintpile/issues/743). Don't add overlapping durations or trade coverage for a shorter run. |

These are experiments, not prerequisites. Keep the simpler workflow if the
extra step doesn't prevent a real failure or reduce time to verified delivery.

## Finishing one reviewed pull request

From the clean, reviewed branch, run `mise run finish-pr PR HEAD_SHA MAIN_SHA`
with full commit IDs for a read-only check. Append `--merge` only after review
to mark a draft ready, recheck it and squash the PR.

For a [native GitHub stack](https://docs.github.com/en/pull-requests/reference/stacked-pull-requests-apis-and-webhooks),
also pass `--stack NUMBER` (the stack number, not the PR number). Only position
one targeting `main` is eligible. Freeze edits and stack changes during landing:
GitHub's asynchronous API accepts an expected head SHA, not a stack or base
lock. Requesting an upper PR could merge its dependencies too. The helper
checks the resulting commit's parent and tree against the reviewed pair.

If a request times out or is unconfirmed, inspect the PR and any pending merge
on GitHub before retrying. Confirm the squash and its push CI, then review
the next layer against the new base and rerun verification and checks.
If GitHub no longer reports stack membership, use the ordinary preflight.

### When a stack position does not reset

The lowest **open** PR isn't necessarily position one. In
[stack #727](https://github.com/guykisel/lintpile/issues/728), GitHub retargeted
PR #726 to `main` after #725 merged, but still reported position two. The same
position could also mean an unmerged dependency. `finish-pr` refuses both,
even if the diff looks right. Don't request a merge of the whole stack.

1. Stop stack edits and agree on one owner. Inspect the full stack on GitHub,
   not just open PRs. For example, replace `STACK` with the stack number:

   ```sh
   gh api repos/guykisel/lintpile/stacks/STACK --jq '.pull_requests[] | {number,state,merged_at,draft}'
   ```

2. Confirm the intended PR is yours, targets current `main` and is the only
   remaining open layer. Verify **every** predecessor merged into the reviewed
   history. Closed without a merge doesn't count. Stop on missing or incomplete
   information, another dependent layer or a queued or pending operation.
3. Only the authorized stack owner should consider unstacking that last PR.
   `gh stack unstack STACK` affects the **stack**, including local tracking;
   `--local` alone doesn't remove GitHub membership. Don't use `sync` as a
   status check: it can rebase and push multiple branches.
4. Read back membership, target, head, base and linked issues. If membership
   is gone, review the resulting diff and run ordinary preflight without
   `--stack`. If anything moved, refresh the checkout and verify the new pair
   first. Wait for checks on the new head even if the tree is identical.

After a restack, [check the cumulative change](architecture-checks.md#checking-a-stack-of-assembly-changes).
A clean last layer can miss an earlier interaction.
