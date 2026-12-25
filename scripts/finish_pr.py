"""Finish one reviewed Lintpile PR from its clean worktree. Read-only by default."""

import argparse
import json
import subprocess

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
      reviewThreads(first: 100) { nodes { isResolved } pageInfo { hasNextPage } }
    }
  }
}
"""


def read(*args):
    return subprocess.check_output(args, encoding="utf-8").strip()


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


def preflight(number, head, base):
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
    threads = data["repository"]["pullRequest"]["reviewThreads"]
    pr = json.loads(read("gh", "pr", "view", number, "--repo", REPO, "--json", FIELDS))
    verify(pr, data["viewer"]["login"], threads, branch, head, base)
    return pr


def finish(number, head, base, merge):
    pr = preflight(number, head, base)
    if not merge:
        print(f"Preflight passed for #{number} at {head}")
        return
    if pr["isDraft"]:
        subprocess.run(["gh", "pr", "ready", number, "--repo", REPO], check=True)
        pr = preflight(number, head, base)
    require(not pr["isDraft"], "Still a draft")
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
    result = json.loads(
        read("gh", "pr", "view", number, "--repo", REPO, "--json", "state,mergeCommit")
    )
    require(result["state"] == "MERGED", "Merge unconfirmed. Check GitHub")
    print("Merged", result["mergeCommit"]["oid"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("number", type=int)
    parser.add_argument("head", help="Full reviewed PR commit SHA")
    parser.add_argument("base", help="Full reviewed main SHA")
    parser.add_argument(
        "--merge", action="store_true", help="Mark ready and squash-merge after checks"
    )
    args = parser.parse_args()
    finish(str(args.number), args.head, args.base, args.merge)
