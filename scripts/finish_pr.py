"""Finish one reviewed Lintpile PR from its clean worktree. Read-only by default."""

import argparse
import json
import re
import subprocess
import time

REPO = "guykisel/lintpile"
JOBS = {"dependencies", "check-and-test (ubuntu-latest)", "check-and-test (windows-latest)"}
FIELDS = (
    "state,isDraft,author,headRepository,baseRefName,baseRefOid,headRefName,headRefOid,"
    "mergeStateStatus,mergeable,reviewDecision,reviewRequests,statusCheckRollup,title"
)
REVIEWS = """
query($number: Int!) {
  viewer { login }
  repository(owner: "guykisel", name: "lintpile") {
    pullRequest(number: $number) {
      headRefOid baseRefOid stack { number baseRefName } stackEntry { position stack { number } }
      reviewThreads(first: 100) { nodes { isResolved } pageInfo { hasNextPage } }
    }
  }
}
"""


def read(*args):
    return subprocess.check_output(args, encoding="utf-8", timeout=30).strip()


def require(condition, reason):
    if not condition:
        raise SystemExit(reason)


def verify(pr, viewer, threads, branch, head, base):
    require(pr["state"] == "OPEN" and pr["baseRefName"] == "main", "Expected an open PR to main")
    require(
        pr["author"]["login"] == viewer and pr["headRepository"]["nameWithOwner"] == REPO,
        "Expected your own same-repository PR",
    )
    require(
        branch and branch != "main" and pr["headRefName"] == branch and pr["headRefOid"] == head,
        "Branch or reviewed head changed",
    )
    require(pr["baseRefOid"] == base, "Base changed. Recheck the diff and CI")
    require(
        not pr["reviewRequests"] and pr["reviewDecision"] in ("", "APPROVED"),
        "Review pending or changes requested",
    )
    require(
        not threads["pageInfo"]["hasNextPage"] and all(t["isResolved"] for t in threads["nodes"]),
        "Review threads unresolved or incomplete",
    )
    checks = pr["statusCheckRollup"]
    require(
        all(
            c.get("conclusion") == "SUCCESS" and c.get("status") == "COMPLETED"
            if c.get("__typename") == "CheckRun"
            else c.get("state") == "SUCCESS"
            for c in checks
        ),
        "Checks pending or unsuccessful",
    )
    require(
        JOBS <= {c.get("name") for c in checks if c.get("workflowName") == "CI"},
        "Missing Lintpile CI jobs",
    )
    require(
        pr["mergeable"] == "MERGEABLE"
        and pr["mergeStateStatus"] in (("CLEAN", "DRAFT") if pr["isDraft"] else ("CLEAN",)),
        "Merge blocked or unknown",
    )


def verify_stack(pull, expected, head, base):
    stack, entry = pull["stack"], pull["stackEntry"]
    if expected is None:
        require(
            stack is None and entry is None, "Native stack: review bottom PR with --stack NUMBER"
        )
        return
    position = entry.get("position") if isinstance(entry, dict) else None
    require(
        expected > 0
        and stack == {"number": expected, "baseRefName": "main"}
        and type(position) is int
        and position > 0
        and entry == {"position": position, "stack": {"number": expected}},
        "Expected membership in the reviewed stack on main",
    )
    require(
        pull["headRefOid"] == head and pull["baseRefOid"] == base,
        "Stack head or base changed. Recheck the diff and CI",
    )
    require(
        position == 1,
        f"Stack #{expected} position {position}: only position 1 is eligible. "
        "Merged predecessors can retain their positions. Inspect the full stack; "
        "see docs/development.md#when-a-stack-position-does-not-reset",
    )


def preflight(number, head, base, stack=None):
    require(not read("git", "status", "--porcelain"), "Dirty worktree")
    require(read("git", "rev-parse", "HEAD") == head, "Expected the full reviewed HEAD")
    branch = read("git", "branch", "--show-current")
    remote = read("git", "ls-remote", "--exit-code", "origin", "refs/heads/main").split()[0]
    require(remote == base, "Remote main moved")
    require(
        read("git", "merge-base", head, base) == base, "Integrate current main and verify again"
    )
    data = json.loads(
        read("gh", "api", "graphql", "-f", "query=" + REVIEWS, "-F", "number=" + number)
    )["data"]
    pull = data["repository"]["pullRequest"]
    verify_stack(pull, stack, head, base)
    threads = pull["reviewThreads"]
    pr = json.loads(read("gh", "pr", "view", number, "--repo", REPO, "--json", FIELDS))
    verify(pr, data["viewer"]["login"], threads, branch, head, base)
    return pr


def merge_single(number, head, pr):
    subprocess.run(
        [
            "gh",
            "pr",
            "merge",
            number,
            "--repo",
            REPO,
            "--squash",
            "--match-head-commit",
            head,
            "--subject",
            f"{pr['title']} (#{number})",
            "--body",
            "",
        ],
        check=True,
    )


def merge_bottom(number, head):
    # The native stack API merges the requested PR AND all open layers below it.
    # Never retry PUT: a timeout can leave a live merge on GitHub.
    path = f"repos/{REPO}/pulls/{number}/merge-async"
    api = ("gh", "api", "-H", "X-GitHub-Api-Version: 2026-03-10")
    result = json.loads(
        read(
            *api,
            "--method",
            "PUT",
            path,
            "-f",
            f"sha={head}",
            "-f",
            "merge_method=squash",
            "-f",
            "merge_action=default",
        )
    )
    request = None
    for _ in range(10):
        if result["status"] != "pending":
            break
        details = result["details"]
        uid = details["uuid"]
        require(
            re.fullmatch(r"[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}", uid)
            and (request is None or request == uid)
            and details["expected_head_sha"] == head
            and details["merge_method"] == "squash"
            and details["merge_action"] in ("default", "direct_merge"),
            "Unexpected pending merge. Inspect GitHub before retrying",
        )
        request = uid
        time.sleep(2)
        result = json.loads(read(*api, f"{path}/{uid}"))
    require(result["status"] == "merged", "Stack merge unconfirmed. Inspect GitHub before retrying")
    sha = result["details"]["sha"]
    require(re.fullmatch("[0-9a-f]{40}", sha), "Missing merge SHA")
    return sha


def confirm_squash(sha, head, base):
    commit = json.loads(read("gh", "api", f"repos/{REPO}/git/commits/{sha}"))
    require(
        commit["sha"] == sha
        and [p["sha"] for p in commit["parents"]] == [base]
        and commit["tree"]["sha"] == read("git", "rev-parse", f"{head}^{{tree}}"),
        "Unexpected squash parent or tree. Inspect GitHub",
    )


def finish(number, head, base, merge, stack=None):
    pr = preflight(number, head, base, stack)
    if not merge:
        print(f"Preflight passed for #{number} at {head}")
        return
    if pr["isDraft"]:
        subprocess.run(["gh", "pr", "ready", number, "--repo", REPO], check=True)
        pr = preflight(number, head, base, stack)
    require(not pr["isDraft"], "Still a draft")
    if stack is not None:
        sha = merge_bottom(number, head)
    else:
        merge_single(number, head, pr)
    result = json.loads(
        read("gh", "pr", "view", number, "--repo", REPO, "--json", "state,mergeCommit")
    )
    require(result["state"] == "MERGED", "Merge unconfirmed. Check GitHub")
    if stack is not None:
        require(result["mergeCommit"]["oid"] == sha, "Stack merge SHA mismatch")
        confirm_squash(sha, head, base)
    print("Merged", result["mergeCommit"]["oid"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("number", type=int)
    parser.add_argument("head", help="Full reviewed PR commit SHA")
    parser.add_argument("base", help="Full reviewed main SHA")
    parser.add_argument(
        "--merge", action="store_true", help="Mark ready and squash-merge after checks"
    )
    parser.add_argument("--stack", type=int, help="Expected native stack number (bottom PR only)")
    args = parser.parse_args()
    finish(str(args.number), args.head, args.base, args.merge, args.stack)
