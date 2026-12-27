"""Offline safeguards for the opt-in merge command."""

import json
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

    def test_explicit_bottom_only(self):
        bottom = dict(
            stack={"number": 8, "baseRefName": "main"},
            stackEntry={"position": 1, "stack": {"number": 8}},
            headRefOid="head",
            baseRefOid="base",
        )
        plain = dict(stack=None, stackEntry=None)
        gate.verify_stack(bottom, 8, "head", "base")
        gate.verify_stack(plain, None, "head", "base")
        for pull, expected in [
            (bottom, None),
            (plain, 8),
            (bottom, 7),
            (bottom | {"stackEntry": None}, 8),
            (bottom | {"stack": None}, 8),
            (bottom | {"stackEntry": {"position": 2, "stack": {"number": 8}}}, 8),
            (bottom | {"stackEntry": {"position": True, "stack": {"number": 8}}}, 8),
            (bottom | {"stackEntry": {"position": 0, "stack": {"number": 8}}}, 8),
            (bottom | {"stackEntry": {"position": 1, "stack": {"number": 9}}}, 8),
            (bottom | {"stack": {"number": 8, "baseRefName": "release"}}, 8),
            (bottom | {"headRefOid": "rebased"}, 8),
            (bottom | {"baseRefOid": "moved"}, 8),
        ]:
            with self.subTest(pull=pull, expected=expected), self.assertRaises(SystemExit):
                gate.verify_stack(pull, expected, "head", "base")

    def stack_snapshot(self, position):
        pull = dict(
            stack={"number": 8, "baseRefName": "main"},
            stackEntry={"position": position, "stack": {"number": 8}},
            headRefOid="head",
            baseRefOid="base",
            reviewThreads=self.threads,
        )
        data = dict(viewer={"login": "owner"}, repository={"pullRequest": pull})
        return [
            "",
            "head",
            "topic",
            "base refs/heads/main",
            "base",
            json.dumps({"data": data}),
            json.dumps(self.pr),
        ]

    @patch("finish_pr.subprocess.run")
    @patch("finish_pr.read")
    def test_later_position_cannot_prove_predecessors_merged(self, read, run):
        # A merged predecessor and a still-open one look alike in this query.
        read.side_effect = self.stack_snapshot(2)
        with self.assertRaisesRegex(SystemExit, "position 2.*predecessors.*docs/development.md"):
            gate.finish("2", "head", "base", True, 8)
        run.assert_not_called()
        self.assertFalse(any("PUT" in c.args for c in read.call_args_list))

    @patch("finish_pr.subprocess.run")
    @patch("finish_pr.read")
    def test_stack_moved_when_marked_ready(self, read, run):
        read.side_effect = self.stack_snapshot(1) + self.stack_snapshot(2)
        with self.assertRaisesRegex(SystemExit, "position 2"):
            gate.finish("2", "head", "base", True, 8)
        run.assert_called_once_with(["gh", "pr", "ready", "2", "--repo", gate.REPO], check=True)
        self.assertFalse(any("PUT" in c.args for c in read.call_args_list))


class StackMergeTests(unittest.TestCase):
    uid = "12345678-1234-1234-1234-123456789abc"
    details = dict(
        uuid=uid, expected_head_sha="head", merge_method="squash", merge_action="direct_merge"
    )
    sha = "a" * 40
    pending = json.dumps(dict(status="pending", details=details))
    merged = json.dumps(dict(status="merged", details={"sha": sha}))
    commit = dict(sha=sha, parents=[dict(sha="base")], tree={"sha": "tree"})

    @patch("finish_pr.time.sleep")
    @patch("finish_pr.read")
    @patch("finish_pr.preflight")
    @patch("finish_pr.subprocess.run")
    def test_pinned_bottom_squash(self, run, check, read, sleep):
        check.return_value = {"isDraft": False}
        read.side_effect = [
            self.pending,
            self.merged,
            json.dumps(dict(state="MERGED", mergeCommit={"oid": self.sha})),
            json.dumps(self.commit),
            "tree",
        ]
        gate.finish("2", "head", "base", False, 8)
        read.assert_not_called()
        gate.finish("2", "head", "base", True, 8)
        check.assert_called_with("2", "head", "base", 8)
        run.assert_not_called()
        put, poll, *_ = read.call_args_list
        path = f"repos/{gate.REPO}/pulls/2/merge-async"
        for field in ["PUT", path, "sha=head", "merge_method=squash", "merge_action=default"]:
            self.assertIn(field, put.args)
        self.assertFalse(any("bypass" in arg for arg in put.args))
        self.assertEqual(poll.args[-1], f"{path}/{self.uid}")
        sleep.assert_called_once()

    @patch("finish_pr.time.sleep")
    @patch("finish_pr.read")
    def test_unconfirmed_never_resubmitted(self, read, sleep):
        for status, details in [
            ("enqueued", {}),
            ("failed", {}),
            ("unknown", {}),
            ("merged", {"sha": "short"}),
            ("pending", {"expected_head_sha": "other"}),
            ("pending", {"merge_method": "merge"}),
            ("pending", {"uuid": "../another"}),
            ("pending", {"merge_action": "merge_queue"}),
            ("pending", {"uuid": "12345678-1234-1234-1234-123456789aaa"}),
            ("pending", {}),
        ]:
            with self.subTest(status=status, details=details), self.assertRaises(SystemExit):
                read.reset_mock()
                response = json.dumps(dict(status=status, details=self.details | details))
                if status == "pending" and not details:
                    read.side_effect = [self.pending] * 11
                else:
                    # A later success must not hide an invalid or changed request.
                    read.side_effect = [self.pending, response, self.merged]
                gate.merge_bottom("2", "head")
            self.assertEqual(sum("PUT" in c.args for c in read.call_args_list), 1)

    @patch("finish_pr.read")
    @patch("finish_pr.preflight", return_value={"isDraft": False})
    def test_pr_and_operation_must_agree(self, check, read):
        read.side_effect = [
            self.merged,
            json.dumps(dict(state="MERGED", mergeCommit={"oid": "b" * 40})),
        ]
        with self.assertRaisesRegex(SystemExit, "SHA mismatch"):
            gate.finish("2", "head", "base", True, 8)

    @patch("finish_pr.read")
    def test_unexpected_squash(self, read):
        for change in [
            dict(sha="other"),
            dict(parents=[dict(sha="moved")]),
            dict(parents=[dict(sha="base"), dict(sha="second")]),
            dict(tree=dict(sha="different")),
        ]:
            with self.subTest(change=change), self.assertRaises(SystemExit):
                read.side_effect = [json.dumps(self.commit | change), "tree"]
                gate.confirm_squash(self.sha, "head", "base")


if __name__ == "__main__":
    unittest.main()
