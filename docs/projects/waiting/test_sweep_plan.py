"""Tests for sweep_plan.py. Synthetic sessions and cards only; no real titles or steps."""
import json
import unittest
from pathlib import Path

import sweep_plan as sp

NOW = "2026-12-28T12:00:00Z"
BLOCKED = "SESSION_STATUS_BUCKET_BLOCKED"
DONE = "SESSION_STATUS_BUCKET_COMPLETED"
FIXTURES = Path(__file__).parent / "fixtures"


def session(n, bucket=BLOCKED, step="", status="SESSION_STATUS_IDLE", updated="2026-12-27T00:00:00Z", title=None):
    return {
        "id": f"session_EXAMPLE{n}", "title": title or f"Example session {n}",
        "session_status": status, "status_bucket": bucket, "updated_at": updated,
        "post_turn_summary": {"needs_action": step} if step else {},
    }


def card(sess, step, occurrence=None, by="waiting-sweep/run1", cid=None, created=1, **kw):
    key = sp.step_key(sess, step, occurrence)
    base = {
        "id": cid or f"card-{sess}-{created}", "project": "waiting", "done": False,
        "created_by": by, "created_ms": created, "tags": [sp.NEEDS_NANO],
        "body": f"key: {key}\nsession: {sess}\nlink: x",
    }
    return {**base, **kw}


def run(sessions=(), cards=(), direct=None, complete=True, occurrences=None):
    return sp.plan({
        "now": NOW, "cards": list(cards), "direct": direct or {},
        "occurrences": occurrences or {},
        "discovery": {"complete": complete, "reason": "page 3 failed", "sessions": list(sessions)},
    })["actions"]


def kinds(actions):
    return [(a["do"], a.get("reason") or a.get("tag")) for a in actions]


class Filing(unittest.TestCase):
    def test_files_a_blocked_session_with_a_choice(self):
        out = run([session(1, step="Approve or deny AskUserQuestion")])
        self.assertEqual(out[0]["do"], "file")
        self.assertEqual(out[0]["tag"], sp.NEEDS_NANO)
        self.assertEqual(out[0]["title"], "Example session 1 has a question open")

    def test_command_step_is_hands_on(self):
        out = run([session(2, step="run the deploy script on the host")])
        self.assertEqual(out[0]["tag"], sp.NEEDS_HANDS)

    def test_unclear_step_defaults_to_nano(self):
        self.assertEqual(sp.classify("pick a direction"), sp.NEEDS_NANO)

    def test_skips_archived_old_and_unblocked(self):
        out = run([
            session(1, status="SESSION_STATUS_ARCHIVED", step="x"),
            session(2, updated="2026-10-01T00:00:00Z"),
            session(3, bucket=DONE),
        ])
        self.assertEqual(out, [])

    def test_same_step_twice_files_nothing_new(self):
        s = session(1, step="pick a direction")
        existing = card("session_EXAMPLE1", "pick a direction")
        self.assertEqual(run([s], [existing], {"session_EXAMPLE1": s}), [])

    def test_repeated_placeholder_with_new_occurrence_is_a_new_step(self):
        step = "Approve or deny AskUserQuestion"
        s = session(1, step=step)
        old = card("session_EXAMPLE1", step, occurrence="evt1")
        out = run([s], [old], {"session_EXAMPLE1": s}, occurrences={"session_EXAMPLE1": "evt2"})
        self.assertEqual(sorted(a["do"] for a in out), ["close", "file"])

    def test_unknown_occurrence_never_churns_an_unchanged_step(self):
        s = session(1, step="pick a direction")
        old = card("session_EXAMPLE1", "pick a direction", occurrence=None)
        self.assertEqual(run([s], [old], {"session_EXAMPLE1": s}), [])


class Closing(unittest.TestCase):
    def test_archived_session_closes_its_owned_card(self):
        c = card("session_EXAMPLE1", "pick a direction")
        read = session(1, status="SESSION_STATUS_ARCHIVED", step="pick a direction")
        self.assertEqual(kinds(run([], [c], {"session_EXAMPLE1": read})), [("close", "session archived or no longer waiting")])

    def test_unblocked_session_closes(self):
        c = card("session_EXAMPLE1", "pick a direction")
        self.assertEqual(run([], [c], {"session_EXAMPLE1": session(1, bucket=DONE)})[0]["do"], "close")

    def test_changed_step_closes(self):
        c = card("session_EXAMPLE1", "pick a direction")
        self.assertEqual(kinds(run([], [c], {"session_EXAMPLE1": session(1, step="another step")})), [("close", "step changed")])

    def test_absence_from_discovery_never_closes(self):
        c = card("session_EXAMPLE1", "pick a direction")
        read = session(1, step="pick a direction")
        self.assertEqual(run([], [c], {"session_EXAMPLE1": read}), [])

    def test_unread_session_is_skipped_not_closed(self):
        c = card("session_EXAMPLE1", "pick a direction")
        self.assertEqual(kinds(run([], [c], {"session_EXAMPLE1": None})), [("skip", "session not read")])

    def test_person_made_card_with_same_tags_link_and_key_is_untouched(self):
        mine = card("session_EXAMPLE1", "pick a direction", by="someone", cid="human")
        gone = session(1, bucket=DONE)
        self.assertEqual(run([], [mine], {"session_EXAMPLE1": gone}), [])

    def test_connector_actor_is_not_the_routine(self):
        mine = card("session_EXAMPLE1", "pick a direction", by="claude-cloud#abc123")
        self.assertEqual(run([], [mine], {"session_EXAMPLE1": session(1, bucket=DONE)}), [])

    def test_duplicate_owned_keys_keep_the_oldest(self):
        a = card("session_EXAMPLE1", "pick a direction", cid="old", created=1)
        b = card("session_EXAMPLE1", "pick a direction", cid="new", created=2)
        s = session(1, step="pick a direction")
        out = run([s], [b, a], {"session_EXAMPLE1": s})
        self.assertEqual(out, [{"do": "close", "card": "new", "reason": "duplicate"}])


class Incomplete(unittest.TestCase):
    def test_incomplete_discovery_files_nothing_but_still_closes_from_direct_reads(self):
        c = card("session_EXAMPLE1", "pick a direction")
        out = run([session(2, step="x")], [c], {"session_EXAMPLE1": session(1, bucket=DONE)}, complete=False)
        self.assertEqual([a["do"] for a in out], ["close", "skip"])
        self.assertIn("discovery incomplete", out[1]["reason"])


class Redaction(unittest.TestCase):
    def test_home_path_step_falls_back_and_is_not_stored(self):
        out = run([session(1, step="run ~/synthetic/step.sh")])
        self.assertEqual(out[0]["title"], "Example session 1 waits on you (see session)")
        self.assertNotIn("~", out[0]["title"] + out[0]["body"])

    def test_unsafe_session_title_uses_the_generic_title(self):
        out = run([session(1, step="pick a direction", title="mail me at a@example.com")])
        self.assertEqual(out[0]["title"], "Session EXAMPLE1 waits on you")

    def test_each_unsafe_shape(self):
        for text in (
            "https://example.com/p?x=1", "a@example.com", "/home/user/f", "C:\\Users\\a\\f",
            "A" * 32, "Bearer abc", "ghp_abcdefgh1234", "api_key=abc",
        ):
            self.assertTrue(sp.unsafe(text), text)

    def test_plain_words_are_safe_and_steps_are_cut(self):
        self.assertFalse(sp.unsafe("pick a direction"))
        self.assertEqual(len(sp.one_line("word " * 100)), sp.STEP_MAX)


class Report(unittest.TestCase):
    def test_needs_nano_cards_that_say_decided_are_reported_only(self):
        c = {"id": "c1", "project": "other", "done": False, "tags": [sp.NEEDS_NANO], "state": "Decided: go"}
        out = run([], [c])
        self.assertEqual(out, [{"do": "report", "card": "c1", "reason": "state says Decided or Shipped"}])


class Golden(unittest.TestCase):
    def test_fixture_plan_is_deterministic(self):
        data = json.loads((FIXTURES / "basic.in.json").read_text())
        want = json.loads((FIXTURES / "basic.out.json").read_text())
        self.assertEqual(sp.plan(data), want)
        self.assertEqual(sp.plan(data), sp.plan(data))


if __name__ == "__main__":
    unittest.main()
