"""Tests for forgejo_pilot_bridge.py (card #1672)."""

from __future__ import annotations

import json
import tempfile
import unittest
from pathlib import Path

import forgejo_pilot_bridge as fb

A, B = "a" * 40, "b" * 40


TRUSTED = frozenset({"baileyrd"})


def node(pr: int = 1, head: str = A, base: str = B, at: str = "2026-12-04T10:00:00Z",
         author: str | None = "baileyrd", cross: bool | None = False) -> dict[str, object]:
    pull: dict[str, object] = {"number": pr, "headRefOid": head, "author": None if author is None else {"login": author}}
    if cross is not None:
        pull["isCrossRepository"] = cross
    return {"enqueuedAt": at, "baseCommit": {"oid": base}, "pullRequest": pull}


def payload(*nodes: dict[str, object]) -> dict[str, object]:
    return {"data": {"repository": {"mergeQueue": {"entries": {"nodes": list(nodes)}}}}}


class ParseQueue(unittest.TestCase):
    def test_reads_entries(self) -> None:
        [e] = fb.parse_queue(payload(node(7)))
        self.assertEqual((e.pr, e.head_sha, e.base_sha), (7, A, B))
        self.assertEqual((e.author, e.cross_repo), ("baileyrd", False))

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
        self.assertEqual(len(fb.run_once(lambda: q, publish, self.state, TRUSTED)), 2)
        self.assertEqual(fb.run_once(lambda: q, publish, self.state, TRUSTED), [])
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
            fb.run_once(lambda: q, flaky, self.state, TRUSTED)
        self.assertEqual(fb.load_seen(self.state), {q[0].attempt})
        self.assertEqual([e.pr for e in fb.run_once(lambda: q, lambda e: 2, self.state, TRUSTED)], [2])

    def test_queue_read_error_propagates(self) -> None:
        def boom() -> list[fb.Enqueue]:
            raise ValueError("GitHub GraphQL errors")
        with self.assertRaises(ValueError):
            fb.run_once(boom, lambda e: 1, self.state, TRUSTED)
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
            copied = fb.run_once(lambda: q, publish, state, TRUSTED)
            self.assertEqual((published, [e.pr for e in copied]), ([1], [1]))
            records = [json.loads(x) for x in state.read_text().splitlines()]
            self.assertEqual([(r["pr"], r.get("outcome"), r.get("reason")) for r in records],
                             [(1, None, None), (2, "excluded", "author"), (3, "excluded", "fork")])
            self.assertEqual(fb.run_once(lambda: q, publish, state, TRUSTED), [])
            self.assertEqual(published, [1])

    def test_trusted_file(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "t"
            p.write_text("# agents\nbaileyrd\n\ndottiusmaximus\n")
            self.assertEqual(fb.load_trusted(p), {"baileyrd", "dottiusmaximus"})
            p.write_text("# nobody\n")
            with self.assertRaisesRegex(ValueError, "no trusted"):
                fb.load_trusted(p)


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
