"""Tests for forgejo_pilot_bridge.py (card #1672)."""

from __future__ import annotations

import io
import json
import tempfile
import unittest
import urllib.error
from pathlib import Path

import forgejo_pilot_bridge as fb

A, B = "a" * 40, "b" * 40


TRUSTED = frozenset({"baileyrd"})


def nosync() -> None:
    return None


GROUP = "d" * 40
FOLLOW = object()  # headCommit that follows the entry's own head and base


def observed_rows(state: Path) -> list[dict[str, object]]:
    return [json.loads(x) for x in fb.observed_path(state).read_text().splitlines()]


def node(pr: int = 1, head: str = A, base: str = B, at: str = "2026-12-04T10:00:00Z",
         author: str | None = "baileyrd", cross: bool | None = False,
         commit: object = FOLLOW, pull_head: str | None = None) -> dict[str, object]:
    """A queue entry; `commit` is the entry's headCommit, `pull_head` the PR's current head."""
    pull: dict[str, object] = {"number": pr, "headRefOid": pull_head or head,
                               "author": None if author is None else {"login": author}}
    if cross is not None:
        pull["isCrossRepository"] = cross
    if commit is FOLLOW:
        commit = {"oid": GROUP, "parents": {"nodes": [{"oid": base}, {"oid": head}]}}
    return {"enqueuedAt": at, "baseCommit": {"oid": base}, "headCommit": commit, "pullRequest": pull}


def payload(*nodes: dict[str, object]) -> dict[str, object]:
    return {"data": {"repository": {"mergeQueue": {"entries": {"nodes": list(nodes)}}}}}


class ParseQueue(unittest.TestCase):
    def test_reads_entries(self) -> None:
        [e] = fb.parse_queue(payload(node(7)))
        self.assertEqual((e.pr, e.head_sha, e.base_sha), (7, A, B))
        self.assertEqual((e.author, e.cross_repo), ("baileyrd", False))
        self.assertEqual((e.group_sha, e.head_pinned), (GROUP, True))

    def test_empty_queue(self) -> None:
        self.assertEqual(fb.parse_queue(payload()), [])

    def test_graphql_errors_raise(self) -> None:
        with self.assertRaisesRegex(ValueError, "GraphQL errors"):
            fb.parse_queue({"errors": [{"message": "Resource not accessible"}]})

    def test_missing_queue_raises(self) -> None:
        with self.assertRaisesRegex(ValueError, "shape"):
            fb.parse_queue({"data": {"repository": {"mergeQueue": None}}})

    def test_bad_sha_and_time_raise(self) -> None:
        for bad in (node(head="abc"), node(at="soon"), node(pr=True), {"enqueuedAt": "x"}):  # type: ignore[arg-type]
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                fb.parse_queue(payload(bad))


LIVE = {  # a real entry read on Hive 2026-12-05 (PR 2132, AWAITING_CHECKS), single-PR group
    "state": "AWAITING_CHECKS", "enqueuedAt": "2026-12-05T10:00:00Z",
    "baseCommit": {"oid": "14fb470c772ed0a2f73ef1e13deeb490546611fe"},
    "headCommit": {"oid": "a0f06bafebcfae7832bfc807bcbb6f3f027bb9fb", "parents": {"nodes": [
        {"oid": "14fb470c772ed0a2f73ef1e13deeb490546611fe"}, {"oid": "e8f5c5d07289932c32054a36f369ce140778f7b2"}]}},
    "pullRequest": {"number": 2132, "headRefOid": "e8f5c5d07289932c32054a36f369ce140778f7b2",
                    "isCrossRepository": False, "author": {"login": "baileyrd"}},
}


class QueuedHead(unittest.TestCase):
    def test_live_entry_shape_is_pinned_to_its_group_commit(self) -> None:
        [e] = fb.parse_queue(payload(LIVE))
        self.assertEqual((e.pr, e.head_pinned, e.group_sha), (2132, True, "a0f06bafebcfae7832bfc807bcbb6f3f027bb9fb"))
        self.assertIsNone(fb.exclusion_reason(e, TRUSTED))

    def test_live_entry_with_a_moved_pr_head_is_unverifiable(self) -> None:
        moved = {**LIVE, "pullRequest": {**LIVE["pullRequest"], "headRefOid": "c" * 40}}  # type: ignore[dict-item]
        [e] = fb.parse_queue(payload(moved))
        self.assertEqual(fb.exclusion_reason(e, TRUSTED), "unverifiable")

    def one(self, **kwargs: object) -> fb.Enqueue:
        return fb.parse_queue(payload(node(**kwargs)))[0]  # type: ignore[arg-type]

    def test_head_that_is_the_entry_commit_is_pinned(self) -> None:
        self.assertTrue(self.one(commit={"oid": A, "parents": {"nodes": []}}).head_pinned)

    def test_changed_pr_head_is_not_pinned(self) -> None:
        moved = self.one(pull_head="c" * 40, commit={"oid": GROUP, "parents": {"nodes": [{"oid": B}, {"oid": A}]}})
        self.assertIs(moved.head_pinned, False)
        self.assertEqual(fb.exclusion_reason(moved, TRUSTED), "unverifiable")

    def test_missing_entry_commit_is_pending_not_pinned(self) -> None:
        pending = self.one(commit=None)
        self.assertIsNone(pending.head_pinned)
        self.assertIsNone(fb.exclusion_reason(pending, TRUSTED))

    def test_malformed_entry_commit_raises(self) -> None:
        for bad in ({"oid": "nope", "parents": {"nodes": []}}, {"oid": A}, {"oid": A, "parents": {"nodes": [{"oid": "x"}]}}):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                self.one(commit=bad)

    def test_unpinned_entry_is_recorded_excluded_never_published(self) -> None:
        q = fb.parse_queue(payload(node(1, pull_head="c" * 40)))
        with tempfile.TemporaryDirectory() as d:
            state, published = Path(d) / "s.jsonl", []
            fb.run_once(nosync, lambda: q, lambda e: published.append(e) or 1, state, TRUSTED)
            [record] = [json.loads(x) for x in state.read_text().splitlines()]
        self.assertEqual((published, record["outcome"], record["reason"]), ([], "excluded", "unverifiable"))

    def test_pending_entry_is_deferred_then_copied_once_pinned(self) -> None:
        pending, pinned = (fb.parse_queue(payload(node(1, commit=c)))[0] for c in (None, FOLLOW))
        with tempfile.TemporaryDirectory() as d:
            state, published = Path(d) / "s.jsonl", []
            def publish(e: fb.Enqueue) -> int:
                published.append(e.attempt)
                return 3
            self.assertEqual(fb.run_once(nosync, lambda: [pending], publish, state, TRUSTED), [])
            self.assertFalse(state.exists())
            self.assertEqual(len(fb.run_once(nosync, lambda: [pinned], publish, state, TRUSTED)), 1)
            self.assertEqual(published, [pinned.attempt])

    def test_deferred_entry_is_observed_once_and_not_marked_seen(self) -> None:
        [pending] = fb.parse_queue(payload(node(1, commit=None)))
        with tempfile.TemporaryDirectory() as d:
            state = Path(d) / "s.jsonl"
            for _ in range(2):
                fb.run_once(nosync, lambda: [pending], lambda e: 3, state, TRUSTED)
            self.assertEqual(fb.load_observed(state), {(pending.attempt, "deferred")})
            self.assertEqual(len(observed_rows(state)), 1)
            self.assertFalse(state.exists())

    def test_deferred_entry_that_vanishes_stays_observed(self) -> None:
        [pending] = fb.parse_queue(payload(node(1, commit=None)))
        with tempfile.TemporaryDirectory() as d:
            state = Path(d) / "s.jsonl"
            fb.run_once(nosync, lambda: [pending], lambda e: 3, state, TRUSTED)
            fb.run_once(nosync, list, lambda e: 3, state, TRUSTED)
            self.assertEqual(fb.load_observed(state), {(pending.attempt, "deferred")})
            self.assertEqual(fb.load_seen(state), set())

    def test_deferred_then_copied_keeps_both_observation_and_record(self) -> None:
        pending, pinned = (fb.parse_queue(payload(node(1, commit=c)))[0] for c in (None, FOLLOW))
        with tempfile.TemporaryDirectory() as d:
            state = Path(d) / "s.jsonl"
            fb.run_once(nosync, lambda: [pending], lambda e: 3, state, TRUSTED)
            fb.run_once(nosync, lambda: [pinned], lambda e: 3, state, TRUSTED)
            self.assertEqual(fb.load_observed(state), {(pending.attempt, "deferred")})
            self.assertEqual(fb.load_seen(state), {pinned.attempt})


class Attempt(unittest.TestCase):
    def test_same_enqueue_same_id(self) -> None:
        a, b = (fb.parse_queue(payload(node()))[0] for _ in range(2))
        self.assertEqual(a.attempt, b.attempt)

    def test_reenqueue_is_new_attempt(self) -> None:
        first = fb.parse_queue(payload(node(at="2026-12-04T10:00:00Z")))[0]
        again = fb.parse_queue(payload(node(at="2026-12-04T11:00:00Z")))[0]
        self.assertNotEqual(first.attempt, again.attempt)

    def test_new_head_is_new_attempt(self) -> None:
        old, new = (fb.parse_queue(payload(node(head=h)))[0] for h in (A, "c" * 40))
        self.assertNotEqual(old.attempt, new.attempt)


class RunOnce(unittest.TestCase):
    def setUp(self) -> None:
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.state = Path(self.dir.name) / "attempts.jsonl"

    def queue(self, *prs: int) -> list[fb.Enqueue]:
        return fb.parse_queue(payload(*(node(pr) for pr in prs)))

    def test_copies_each_enqueue_once(self) -> None:
        published: list[int] = []
        def publish(e: fb.Enqueue) -> int:
            published.append(e.pr)
            return 100 + e.pr
        q = self.queue(1, 2)
        self.assertEqual(len(fb.run_once(nosync, lambda: q, publish, self.state, TRUSTED)), 2)
        self.assertEqual(fb.run_once(nosync, lambda: q, publish, self.state, TRUSTED), [])
        self.assertEqual(published, [1, 2])
        records = [json.loads(x) for x in self.state.read_text().splitlines()]
        self.assertEqual([r["forgejo_pr"] for r in records], [101, 102])

    def test_failure_leaves_enqueue_unseen(self) -> None:
        q = self.queue(1, 2)
        def flaky(e: fb.Enqueue) -> int:
            if e.pr == 2:
                raise RuntimeError("push refused")
            return 1
        with self.assertRaisesRegex(RuntimeError, "push refused"):
            fb.run_once(nosync, lambda: q, flaky, self.state, TRUSTED)
        self.assertEqual(fb.load_seen(self.state), {q[0].attempt})
        self.assertEqual([e.pr for e in fb.run_once(nosync, lambda: q, lambda e: 2, self.state, TRUSTED)], [2])

    def test_queue_read_error_propagates(self) -> None:
        def boom() -> list[fb.Enqueue]:
            raise ValueError("GitHub GraphQL errors")
        with self.assertRaises(ValueError):
            fb.run_once(nosync, boom, lambda e: 1, self.state, TRUSTED)
        self.assertFalse(self.state.exists())


class Gate(unittest.TestCase):
    def reason(self, **kwargs: object) -> str | None:
        [entry] = fb.parse_queue(payload(node(**kwargs)))  # type: ignore[arg-type]
        return fb.exclusion_reason(entry, TRUSTED)

    def test_trusted_same_repo_passes(self) -> None:
        self.assertIsNone(self.reason())

    def test_fork_excluded(self) -> None:
        self.assertEqual(self.reason(cross=True), "fork")

    def test_untrusted_author_excluded(self) -> None:
        self.assertEqual(self.reason(author="mallory"), "author")

    def test_missing_author_or_fork_flag_is_unverifiable(self) -> None:
        self.assertEqual(self.reason(author=None), "unverifiable")
        self.assertEqual(self.reason(cross=None), "unverifiable")

    def test_unverifiable_beats_fork(self) -> None:
        self.assertEqual(self.reason(author=None, cross=True), "unverifiable")

    def test_excluded_entry_is_recorded_not_published(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            state = Path(d) / "attempts.jsonl"
            q = fb.parse_queue(payload(node(1), node(2, author="mallory"), node(3, cross=True)))
            published: list[int] = []
            def publish(e: fb.Enqueue) -> int:
                published.append(e.pr)
                return 9
            copied = fb.run_once(nosync, lambda: q, publish, state, TRUSTED)
            self.assertEqual((published, [e.pr for e in copied]), ([1], [1]))
            records = [json.loads(x) for x in state.read_text().splitlines()]
            self.assertEqual([(r["pr"], r.get("outcome"), r.get("reason")) for r in records],
                             [(1, None, None), (2, "excluded", "author"), (3, "excluded", "fork")])
            self.assertEqual(fb.run_once(nosync, lambda: q, publish, state, TRUSTED), [])
            self.assertEqual(published, [1])

    def test_trusted_file(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "t"
            p.write_text("# agents\nbaileyrd\n\ndottiusmaximus\n")
            self.assertEqual(fb.load_trusted(p), {"baileyrd", "dottiusmaximus"})
            p.write_text("# nobody\n")
            with self.assertRaisesRegex(ValueError, "no trusted"):
                fb.load_trusted(p)


def config(url: str = "http://127.0.0.1:3000", repo: str = fb.SHADOW_REPO, cache: Path = Path("/nonexistent")) -> fb.Config:
    return fb.Config("Rusty-Mill/rusty_mill", "ghtoken", url, "fjtoken", cache, repo)


class Destination(unittest.TestCase):
    def test_local_and_private_origins_pass(self) -> None:
        for url in ("http://127.0.0.1:3000", "http://localhost:3000", "http://192.168.10.174:3000", "https://10.0.0.5"):
            with self.subTest(url=url):
                self.assertEqual(config(url).forgejo_git, f"{url}/rusty-mill/rusty_mill.git")

    def test_github_and_public_hosts_refused(self) -> None:
        for url in ("https://github.com", "http://8.8.8.8:3000", "http://forge.example.com", "ssh://127.0.0.1",
                    "http://u:p@127.0.0.1:3000", "http://127.0.0.1:3000/extra", "http://127.0.0.1:3000?x=1", ""):
            with self.subTest(url=url), self.assertRaises(ValueError):
                config(url)

    def test_only_the_shadow_repo(self) -> None:
        self.assertIsNotNone(config(repo="Rusty-Mill/Rusty_Mill"))
        for repo in ("Other/production", "rusty-mill/other", "rusty-mill/rusty_mill/x"):
            with self.subTest(repo=repo), self.assertRaises(ValueError):
                config(repo=repo)


class FakeGit:
    """Records git calls; `main` and the PR head resolve to the given shas."""

    def __init__(self, main: str = A, pull: str = A, fail_push: bool = False) -> None:
        self.calls: list[tuple[str, ...]] = []
        self.main, self.pull, self.fail_push = main, pull, fail_push

    def __call__(self, cache: Path, *args: str, header: str | None = None) -> str:
        self.calls.append(args)
        if args[0] == "rev-parse":
            return (self.pull if "pull" in args[1] else self.main) + "\n"
        if args[0] == "push" and self.fail_push:
            raise RuntimeError("push refused")
        return ""

    def pushes(self) -> list[str]:
        return [a[-1] for a in self.calls if a[0] == "push"]


class Sync(unittest.TestCase):
    def setUp(self) -> None:
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.cfg = config(cache=Path(self.dir.name))

    def test_pushes_both_refs_then_only_when_main_moves(self) -> None:
        git = FakeGit(main=A)
        sync = fb.make_sync(self.cfg, git)
        self.assertTrue(sync())
        self.assertEqual(git.pushes(), [f"{A}:refs/heads/github/main", f"{A}:refs/heads/shadow/main"])
        self.assertFalse(sync())
        self.assertEqual(len(git.pushes()), 2)
        git.main = B
        self.assertTrue(sync())
        self.assertEqual(git.pushes()[2:], [f"{B}:refs/heads/github/main", f"{B}:refs/heads/shadow/main"])

    def test_failed_push_leaves_main_unsynced(self) -> None:
        with self.assertRaisesRegex(RuntimeError, "push refused"):
            fb.make_sync(self.cfg, FakeGit(fail_push=True))()
        git = FakeGit()
        self.assertTrue(fb.make_sync(self.cfg, git)())

    def test_runs_every_pass_even_with_nothing_queued(self) -> None:
        calls: list[str] = []
        with tempfile.TemporaryDirectory() as d:
            fb.run_once(lambda: calls.append("sync"), list, lambda e: 1, Path(d) / "s.jsonl", TRUSTED)
        self.assertEqual(calls, ["sync"])

    def test_sync_failure_stops_the_pass_before_the_queue_is_read(self) -> None:
        def boom() -> None:
            raise RuntimeError("fetch failed")
        read: list[int] = []
        with tempfile.TemporaryDirectory() as d, self.assertRaisesRegex(RuntimeError, "fetch failed"):
            fb.run_once(boom, lambda: read.append(1) or [], lambda e: 1, Path(d) / "s.jsonl", TRUSTED)
        self.assertEqual(read, [])


class Publish(unittest.TestCase):
    def setUp(self) -> None:
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.cfg = config(cache=Path(self.dir.name))
        [self.entry] = fb.parse_queue(payload(node(5)))

    def pr_http(self, rows: list[dict[str, object]]):  # type: ignore[no-untyped-def]
        self.posts: list[dict[str, object]] = []
        def http(url: str, headers: dict[str, str], body: dict[str, object] | None = None) -> object:
            if body is None:
                return rows
            self.posts.append(body)
            return {"number": 42}
        return http

    def test_pushes_only_the_exact_queued_head(self) -> None:
        git = FakeGit(pull=A)
        number = fb.make_publisher(self.cfg, git, self.pr_http([]))(self.entry)
        self.assertEqual(number, 42)
        self.assertEqual(git.pushes(), [f"{A}:refs/heads/shadow-pr/{self.entry.attempt}"])
        self.assertEqual(self.posts[0]["base"], "shadow/main")

    def test_moved_head_is_superseded_and_never_pushed(self) -> None:
        git = FakeGit(pull="c" * 40)
        with self.assertRaises(fb.Superseded):
            fb.make_publisher(self.cfg, git, self.pr_http([]))(self.entry)
        self.assertEqual(git.pushes(), [])

    def test_superseded_entry_is_skipped_without_a_record(self) -> None:
        q = fb.parse_queue(payload(node(1), node(2)))
        def publish(e: fb.Enqueue) -> int:
            if e.pr == 1:
                raise fb.Superseded("head moved")
            return 7
        with tempfile.TemporaryDirectory() as d:
            state = Path(d) / "s.jsonl"
            self.assertEqual([e.pr for e in fb.run_once(nosync, lambda: q, publish, state, TRUSTED)], [2])
            self.assertEqual(fb.load_seen(state), {q[1].attempt})

    def test_superseded_entry_is_observed_and_stays_retryable(self) -> None:
        [entry] = fb.parse_queue(payload(node(1)))
        def moved(e: fb.Enqueue) -> int:
            raise fb.Superseded("head moved")
        with tempfile.TemporaryDirectory() as d:
            state = Path(d) / "s.jsonl"
            fb.run_once(nosync, lambda: [entry], moved, state, TRUSTED)
            fb.run_once(nosync, lambda: [entry], moved, state, TRUSTED)
            self.assertEqual(fb.load_observed(state), {(entry.attempt, "superseded")})
            self.assertEqual(len(observed_rows(state)), 1)
            self.assertEqual(len(fb.run_once(nosync, lambda: [entry], lambda e: 5, state, TRUSTED)), 1)

    def test_existing_pr_is_recovered_not_recreated(self) -> None:
        branch = f"shadow-pr/{self.entry.attempt}"
        rows = [{"number": 9, "head": {"ref": "other"}, "base": {"ref": "shadow/main"}},
                {"number": 11, "head": {"ref": branch}, "base": {"ref": "shadow/main"}}]
        self.assertEqual(fb.open_forgejo_pr(self.cfg, self.entry, branch, self.pr_http(rows)), 11)
        self.assertEqual(self.posts, [])

    def test_recovery_searches_later_pages(self) -> None:
        branch = "shadow-pr/x"
        page1 = [{"number": i, "head": {"ref": f"b{i}"}, "base": {"ref": "shadow/main"}} for i in range(fb.PR_PAGE)]
        page2 = [{"number": 99, "head": {"ref": branch}, "base": {"ref": "shadow/main"}}]
        pages = {"page=1": page1, "page=2": page2}
        def http(url: str, headers: dict[str, str], body: object = None) -> object:
            return next(v for k, v in pages.items() if k in url)
        self.assertEqual(fb.find_forgejo_pr(self.cfg, branch, http), 99)

    def test_refused_pr_raises_with_context(self) -> None:
        def http(url: str, headers: dict[str, str], body: dict[str, object] | None = None) -> object:
            if body is None:
                return []
            raise urllib.error.HTTPError(url, 422, "bad", {}, io.BytesIO(b"nope"))  # type: ignore[arg-type]
        with self.assertRaisesRegex(RuntimeError, "refused PR"):
            fb.open_forgejo_pr(self.cfg, self.entry, "shadow-pr/x", http)


class Helpers(unittest.TestCase):
    def test_basic_header(self) -> None:
        self.assertEqual(fb.basic_header("u", "t"), "Authorization: Basic dTp0")

    def test_empty_token_file_raises(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "t"
            p.write_text("\n")
            with self.assertRaisesRegex(ValueError, "empty"):
                fb.read_token(p)


if __name__ == "__main__":
    unittest.main()
