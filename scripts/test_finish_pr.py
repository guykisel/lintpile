"""Offline safeguards for the opt-in merge command."""

import unittest
from unittest.mock import patch

import finish_pr as gate


class FinishTests(unittest.TestCase):
    def setUp(self):
        self.page_info = {"hasNextPage": False}
        self.nodes: list[dict[str, bool]] = []
        self.threads = {"nodes": self.nodes, "pageInfo": self.page_info}
        self.checks = [
            {
                "__typename": "CheckRun",
                "workflowName": "CI",
                "name": name,
                "conclusion": "SUCCESS",
                "status": "COMPLETED",
            }
            for name in gate.JOBS
        ]
        self.pr = dict(
            state="OPEN",
            isDraft=True,
            author={"login": "owner"},
            headRepository={"nameWithOwner": gate.REPO},
            headRefName="topic",
            headRefOid="head",
            baseRefName="main",
            baseRefOid="base",
            reviewDecision="",
            reviewRequests=[],
            mergeable="MERGEABLE",
            mergeStateStatus="DRAFT",
            title="A change",
            statusCheckRollup=self.checks,
        )

    def verify(self, **changes):
        gate.verify(self.pr | changes, "owner", self.threads, "topic", "head", "base")

    def test_same_job_names_from_another_workflow_do_not_count(self):
        unrelated = [check | {"workflowName": "Other"} for check in self.checks]
        with self.assertRaisesRegex(SystemExit, "Missing Lintpile CI jobs"):
            self.verify(statusCheckRollup=unrelated)

    def test_requires_complete_checks_and_current_review(self):
        self.verify()
        checks = self.checks
        for change in [
            dict(state="CLOSED"),
            dict(headRefOid="other"),
            dict(baseRefOid="other"),
            dict(baseRefName="release"),
            dict(headRefName="another"),
            dict(author={"login": "other"}),
            dict(headRepository={"nameWithOwner": "fork/lintpile"}),
            dict(reviewRequests=["reviewer"]),
            dict(reviewDecision="CHANGES_REQUESTED"),
            dict(mergeable="UNKNOWN"),
            dict(mergeStateStatus="BLOCKED"),
            dict(isDraft=False),
            dict(statusCheckRollup=[]),
            dict(statusCheckRollup=checks[1:]),
            dict(statusCheckRollup=checks + [{"state": "PENDING"}]),
            dict(statusCheckRollup=checks + [checks[0] | {"conclusion": "FAILURE"}]),
        ]:
            with self.subTest(change=change), self.assertRaises(SystemExit):
                self.verify(**change)
        self.page_info["hasNextPage"] = True
        with self.assertRaises(SystemExit):
            self.verify()
        self.page_info["hasNextPage"] = False
        self.nodes.append({"isResolved": False})
        with self.assertRaises(SystemExit):
            self.verify()

    @patch("finish_pr.subprocess.run")
    @patch("finish_pr.preflight")
    def test_read_only_and_stale_after_ready(self, check, run):
        check.side_effect = [self.pr, self.pr, SystemExit("head moved")]
        gate.finish("2", "head", "base", False)
        run.assert_not_called()
        with self.assertRaises(SystemExit):
            gate.finish("2", "head", "base", True)
        run.assert_called_once_with(["gh", "pr", "ready", "2", "--repo", gate.REPO], check=True)

    @patch("finish_pr.read", return_value='{"state":"MERGED","mergeCommit":{"oid":"sha"}}')
    @patch("finish_pr.subprocess.run")
    @patch("finish_pr.preflight")
    def test_pinned_squash(self, check, run, read):
        check.return_value = self.pr | {"isDraft": False, "mergeStateStatus": "CLEAN"}
        gate.finish("2", "head", "base", True)
        args = run.call_args.args[0]
        self.assertIn("--squash", args)
        self.assertEqual(args[args.index("--match-head-commit") + 1], "head")
        self.assertNotIn("--admin", args)


if __name__ == "__main__":
    unittest.main()
