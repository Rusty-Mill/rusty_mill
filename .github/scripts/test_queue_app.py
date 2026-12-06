import json
import unittest

from queue_app import APP_ID, APP_SLUG, ENQUEUE, INSTALL, PERMS, READ_PR, ROOT, RULESET, Refused, submit

HEAD = "a" * 40


class GitHub:
    def __init__(self):
        self.ops = []
        self.actual_head = HEAD
        self.queued = False
        self.gate = "success"
        self.bypass = None
        self.ruleset_revision = "first"
        self.app = APP_SLUG
        self.extra_repo = False
        self.mutation_lost = False
        self.revocation_lost = False

    def __call__(self, token, method, path, body=None):
        self.ops.append((method, path, body))
        if path == "/app":
            return {"id": int(APP_ID), "slug": self.app}
        if path == f"{ROOT}/installation":
            return {"id": INSTALL, "repository_selection": "selected"}
        if path == f"/app/installations/{INSTALL}/access_tokens":
            assert body["repositories"] == ["rusty_mill"]
            return {"permissions": body["permissions"], "token": "mock-token"}
        if path.startswith("/installation/repositories"):
            return {"total_count": 2 if self.extra_repo else 1,
                    "repositories": [{"full_name": "Rusty-Mill/rusty_mill"}]}
        if path == "/installation/token":
            if self.revocation_lost:
                raise Refused("simulated revoke failure")
            return None
        if path == f"{ROOT}/pulls/1994":
            return {"state": "open", "draft": False, "mergeable_state": "clean",
                    "head": {"sha": self.actual_head},
                    "base": {"ref": "main", "repo": {"full_name": "Rusty-Mill/rusty_mill"}}}
        if path == f"{ROOT}/rulesets/{RULESET}":
            return {"id": RULESET, "updated_at": self.ruleset_revision, "enforcement": "active",
                    **({} if self.bypass is None else {"bypass_actors": self.bypass}),
                    "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH"], "exclude": []}},
                    "rules": [
                        {"type": "merge_queue", "parameters": {"merge_method": "MERGE"}},
                        {"type": "required_status_checks", "parameters": {"required_status_checks":
                            [{"context": "required-gate", "integration_id": 15368}]}},
                    ]}
        if path.startswith(f"{ROOT}/commits/"):
            return {"total_count": 1, "check_runs": [
                {"name": "required-gate", "head_sha": self.actual_head, "status": "completed",
                 "conclusion": self.gate, "app": {"id": 15368}},
            ]}
        if path == "/graphql" and body["query"] == READ_PR:
            return {"data": {"repository": {"pullRequest": {"id": "mock-pr",
                    "state": "OPEN", "isDraft": False, "baseRefName": "main", "headRefOid": self.actual_head,
                    "isMergeQueueEnabled": True, "isInMergeQueue": self.queued, "autoMergeRequest": None}}}}
        if path == "/graphql" and body["query"] == ENQUEUE:
            if self.mutation_lost:
                raise Refused("simulated response loss")
            return {"data": {"enqueuePullRequest": {"mergeQueueEntry": {"id": "mock-entry"}}}}
        raise AssertionError((method, path))

    def mutations(self):
        return [b["variables"] for method, path, b in self.ops
                if path == "/graphql" and b["query"] == ENQUEUE]


class QueueTests(unittest.TestCase):
    def setUp(self):
        self.gh = GitHub()
        baseline = GitHub()
        baseline.bypass = []
        self.audited = baseline("test-auditor", "GET", f"{ROOT}/rulesets/{RULESET}")

    def submit(self, enqueue=True, number=1994, head=HEAD):
        return submit(number, head, enqueue=enqueue, signer=lambda _: b"mock-signature",
                      call=self.gh, check_review=lambda n, h: n == 1994 and h == HEAD,
                      read_audited_rule=lambda: self.audited)

    def test_one_exact_queued_head(self):
        self.assertEqual(self.submit()["entry"], "mock-entry")
        self.assertEqual(self.gh.mutations(), [{"id": "mock-pr", "head": HEAD}])
        self.assertIn("jump:false", ENQUEUE)
        self.assertEqual(self.gh.ops[-1][:2], ("DELETE", "/installation/token"))

    def test_read_only(self):
        self.assertEqual(self.submit(False)["status"], "verified")
        self.assertFalse(self.gh.mutations())
        self.assertEqual(self.gh.ops[2][2]["permissions"], dict.fromkeys(PERMS, "read"))

    def test_bad_input_never_reaches_signer_or_api(self):
        with self.assertRaises(Refused):
            self.submit(head="main")
        with self.assertRaises(Refused):
            self.submit(number=True)
        self.assertFalse(self.gh.ops)

    def test_rejects_changed_scope_head_or_gate_and_existing_entry(self):
        for attr, value in [("actual_head", "b" * 40), ("queued", True), ("gate", "failure"),
                            ("ruleset_revision", "changed"), ("bypass", [{"actor_id": 10}]), ("app", "wrong"), ("extra_repo", True)]:
            with self.subTest(attr=attr):
                self.setUp()
                setattr(self.gh, attr, value)
                with self.assertRaises(Refused):
                    self.submit()
                self.assertFalse(self.gh.mutations())

    def test_untrusted_or_missing_review_does_not_mint_token(self):
        for check in [None, lambda n, h: False, lambda n, h: "approved"]:
            with self.subTest(check=check), self.assertRaisesRegex(Refused, "No trusted"):
                submit(1994, HEAD, enqueue=True, signer=lambda _: b"mock-signature",
                       call=self.gh, check_review=check)
        self.assertFalse(self.gh.ops)

    def test_missing_bypass_visibility_never_creates_a_token(self):
        self.audited.pop("bypass_actors")
        with self.assertRaisesRegex(Refused, "No bypass-visible"):
            self.submit()
        self.assertFalse(self.gh.ops)

    def test_lost_response_not_retried(self):
        self.gh.mutation_lost = True
        with self.assertRaisesRegex(Refused, "outcome unverified"):
            self.submit()
        self.assertEqual(len(self.gh.mutations()), 1)
        self.assertEqual(self.gh.ops[-1][:2], ("DELETE", "/installation/token"))

    def test_revocation_error_does_not_erase_queue_receipt(self):
        self.gh.revocation_lost = True
        result = self.submit()
        self.assertEqual(result["status"], "enqueued")
        self.assertNotIn("mock-token", json.dumps(result))


if __name__ == "__main__":
    unittest.main()
