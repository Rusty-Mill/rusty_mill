"""Tests for sweep_plan.py. Synthetic sessions and cards only; no real titles or steps."""
import json
import unittest
from pathlib import Path

import sweep_plan as sp

NOW = "2026-12-28T12:00:00Z"
BLOCKED = "SESSION_STATUS_BUCKET_BLOCKED"
DONE = "SESSION_STATUS_BUCKET_COMPLETED"
FIXTURES = Path(__file__).parent / "fixtures"


def session(n, bucket=BLOCKED, step="", status="SESSION_STATUS_IDLE", updated="2026-12-27T00:00:00Z", title=None, occurrence=None):
    out = {
        "id": f"session_EXAMPLE{n}", "title": title or f"Example session {n}",
        "session_status": status, "status_bucket": bucket, "updated_at": updated,
        "post_turn_summary": {"needs_action": step} if step else {},
    }
    if occurrence:
        out["occurrence"] = occurrence
    return out


def card(sess, step, occurrence=None, by="waiting-sweep/run1", cid=None, created=1, **kw):
    key = sp.step_key(sess, step, occurrence)
    base = {
        "id": cid or f"card-{sess}-{created}", "project": "waiting", "done": False, "rev": 7,
        "created_by": by, "created_ms": created, "tags": [sp.NEEDS_NANO],
        "body": (
            f"key: {key}\ndigest: {sp.step_digest(sess, step)}\n"
            f"occurrence: {occurrence or 'unknown'}\nsession: {sess}\nlink: x"
        ),
    }
    return {**base, **kw}


COMPLETE = {"waiting": {"complete": True}, "others": {"complete": True}}


def run(sessions=(), cards=(), direct=None, complete=True, occurrences=None, inventory=COMPLETE):
    return sp.plan({
        "now": NOW, "cards": list(cards), "direct": direct or {}, "inventory": inventory,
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

    def test_repeated_placeholder_with_known_different_events_is_a_new_step(self):
        step = "Approve or deny AskUserQuestion"
        old = card("session_EXAMPLE1", step, occurrence="evt1")
        read = session(1, step=step, occurrence="evt2")
        out = run([read], [old], {"session_EXAMPLE1": read}, occurrences={"session_EXAMPLE1": "evt2"})
        self.assertEqual(kinds(out), [("close", "repeated question"), ("file", "needs-nano")])


class OccurrenceTransitions(unittest.TestCase):
    """Event ids only ever decide a repeat when both are known and fresh direct evidence says so."""
    STEP = "pick a direction"

    def check(self, card_occ, read_occ, disc_occ, want):
        old = card("session_EXAMPLE1", self.STEP, occurrence=card_occ)
        read = session(1, step=self.STEP, occurrence=read_occ)
        out = run([session(1, step=self.STEP)], [old], {"session_EXAMPLE1": read},
                  occurrences={"session_EXAMPLE1": disc_occ})
        self.assertEqual([a["do"] for a in out], want)

    def test_known_to_missing_does_not_churn(self):
        self.check("evt1", None, None, [])

    def test_missing_to_known_does_not_churn(self):
        self.check(None, "evt1", "evt1", [])

    def test_known_to_same_does_not_churn(self):
        self.check("evt1", "evt1", "evt1", [])

    def test_known_to_different_is_a_repeat(self):
        self.check("evt1", "evt2", "evt2", ["close", "file"])

    def test_text_change_with_missing_event_still_closes(self):
        old = card("session_EXAMPLE1", self.STEP, occurrence="evt1")
        read = session(1, step="another step")
        out = run([], [old], {"session_EXAMPLE1": read})
        self.assertEqual(kinds(out), [("close", "step changed")])

    def test_absent_or_contradictory_direct_evidence_is_skipped(self):
        old = card("session_EXAMPLE1", self.STEP, occurrence="evt1")
        for read in ({}, {"id": "session_EXAMPLE9", "status_bucket": BLOCKED}, {"id": "session_EXAMPLE1"}):
            self.assertEqual(kinds(run([], [old], {"session_EXAMPLE1": read})),
                             [("skip", "evidence missing or contradictory")])

    def test_old_card_not_closed_blocks_a_new_filing(self):
        old = card("session_EXAMPLE1", self.STEP, occurrence="evt1")
        out = run([session(1, step="another step")], [old], {"session_EXAMPLE1": None})
        self.assertEqual(kinds(out), [("skip", "session not read")])

    def test_discovery_alone_never_closes(self):
        old = card("session_EXAMPLE1", self.STEP, occurrence="evt1")
        out = run([session(1, step="another step")], [old], {})
        self.assertEqual(kinds(out), [("skip", "session not read")])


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
        self.assertEqual(out, [{"do": "close", "card": "new", "rev": 7, "reason": "duplicate"}])


class Reconciliation(unittest.TestCase):
    """Filing never rests on a stale discovery snapshot when fresh direct evidence disagrees."""
    STEP = "pick a direction"

    def test_discovery_says_waiting_but_direct_says_finished(self):
        old = card("session_EXAMPLE1", self.STEP, occurrence="evt1")
        out = run([session(1, step=self.STEP)], [old], {"session_EXAMPLE1": session(1, bucket=DONE)},
                  occurrences={"session_EXAMPLE1": "evt1"})
        self.assertEqual(kinds(out), [("close", "session archived or no longer waiting"),
                                      ("skip", "direct read says the session is finished")])

    def test_direct_shows_a_new_step_but_discovery_is_stale(self):
        old = card("session_EXAMPLE1", self.STEP, occurrence="evt1")
        out = run([session(1, step=self.STEP)], [old], {"session_EXAMPLE1": session(1, step="step B", occurrence="evt2")},
                  occurrences={"session_EXAMPLE1": "evt1"})
        self.assertEqual(kinds(out), [("close", "step changed"),
                                      ("skip", "discovery and direct read disagree on the step")])

    def test_stale_event_id_defers_the_refile(self):
        old = card("session_EXAMPLE1", self.STEP, occurrence="evt1")
        out = run([session(1, step=self.STEP)], [old], {"session_EXAMPLE1": session(1, step=self.STEP, occurrence="evt2")},
                  occurrences={"session_EXAMPLE1": "evt1"})
        self.assertEqual(kinds(out), [("close", "repeated question"),
                                      ("skip", "discovery and direct read disagree on the event")])

    def test_partial_direct_status_is_not_evidence(self):
        old = card("session_EXAMPLE1", self.STEP, occurrence="evt1")
        for read in (
            {"id": "session_EXAMPLE1", "session_status": "SESSION_STATUS_IDLE"},
            {"id": "session_EXAMPLE1", "status_bucket": "SESSION_STATUS_BUCKET_SOMETHING_NEW"},
        ):
            self.assertEqual(kinds(run([], [old], {"session_EXAMPLE1": read})),
                             [("skip", "evidence missing or contradictory")])

    def test_positive_archived_evidence_alone_is_enough(self):
        old = card("session_EXAMPLE1", self.STEP)
        read = {"id": "session_EXAMPLE1", "session_status": sp.ARCHIVED}
        self.assertEqual(run([], [old], {"session_EXAMPLE1": read})[0]["do"], "close")

    def test_repeated_discovery_entries_file_once_from_the_latest(self):
        a = session(1, step="old step", updated="2026-12-26T00:00:00Z")
        b = session(1, step="new step", updated="2026-12-27T00:00:00Z")
        out = run([a, b, a])
        self.assertEqual([x["do"] for x in out], ["file"])
        self.assertEqual(out[0]["title"], "new step")


class SummaryEvidence(unittest.TestCase):
    """A summary the connector did not positively give is never an empty step."""
    STEP = "Choose test layout"

    def direct_run(self, read, occurrence="E1"):
        old = card("session_EXAMPLE1", self.STEP, occurrence=occurrence)
        disc = session(1, step=self.STEP)
        return run([disc], [old], {"session_EXAMPLE1": read}, occurrences={"session_EXAMPLE1": occurrence})

    def test_blocked_read_without_a_summary_keeps_the_card_and_files_nothing(self):
        read = {"id": "session_EXAMPLE1", "status_bucket": BLOCKED, "occurrence": "E1"}
        self.assertEqual(kinds(self.direct_run(read)), [("skip", "summary evidence missing")])

    def test_settled_read_without_a_summary_keeps_the_card(self):
        read = {"id": "session_EXAMPLE1", "status_bucket": DONE}
        self.assertEqual(kinds(self.direct_run(read)), [("skip", "summary evidence missing")])

    def test_null_and_malformed_summaries_are_not_evidence(self):
        for bucket in (BLOCKED, DONE):
            for summary in (None, "text", ["x"]):
                read = {"id": "session_EXAMPLE1", "status_bucket": bucket, "post_turn_summary": summary}
                self.assertEqual(kinds(self.direct_run(read)), [("skip", "summary evidence missing")])

    def test_non_string_needs_action_is_malformed(self):
        for bucket in (BLOCKED, DONE):
            for value in (5, None, ["x"]):
                read = {"id": "session_EXAMPLE1", "status_bucket": bucket, "post_turn_summary": {"needs_action": value}}
                self.assertEqual(kinds(self.direct_run(read)), [("skip", "summary evidence malformed")])

    def test_an_absent_needs_action_in_an_explicit_summary_is_an_empty_step(self):
        read = {"id": "session_EXAMPLE1", "status_bucket": DONE, "post_turn_summary": {"recent_action": "x"}}
        self.assertEqual(kinds(self.direct_run(read))[0], ("close", "session archived or no longer waiting"))

    def test_blocked_with_an_explicit_empty_summary_keeps_the_card(self):
        read = session(1, bucket=BLOCKED, occurrence="E1")
        self.assertEqual(kinds(self.direct_run(read)), [("skip", "blocked with no step in the summary: card kept")])

    def test_settled_with_an_explicit_empty_summary_closes(self):
        out = self.direct_run(session(1, bucket=DONE))
        self.assertEqual(kinds(out)[0], ("close", "session archived or no longer waiting"))

    def test_changed_step_in_an_explicit_summary_still_closes(self):
        out = self.direct_run(session(1, step="another step", occurrence="E1"))
        self.assertEqual(kinds(out)[0], ("close", "step changed"))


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

    def test_secret_shapes_straddling_the_cut_are_caught_before_truncating(self):
        for step in (
            ("choose " * 16) + "token=" + ("A" * 40),
            ("x " * 55) + ("B" * 40),
            ("see " * 29) + "https://example.com/p?q=1",
        ):
            title = sp.render_title("session_EXAMPLE1", "Example session 1", step)
            self.assertEqual(title, "Example session 1 waits on you (see session)")
            self.assertNotIn("choose", title)

    def test_long_unsafe_session_title_uses_generic(self):
        title = sp.render_title("session_EXAMPLE1", ("w " * 70) + ("C" * 40), "pick a direction")
        self.assertEqual(title, "Session EXAMPLE1 waits on you")

    def test_plain_words_are_safe_and_steps_are_cut(self):
        self.assertFalse(sp.unsafe("pick a direction"))
        self.assertEqual(len(sp.one_line("word " * 100)), sp.STEP_MAX)


class Report(unittest.TestCase):
    def test_needs_nano_cards_that_say_decided_are_reported_only(self):
        c = {"id": "c1", "project": "other", "done": False, "tags": [sp.NEEDS_NANO], "state": "Decided: go"}
        out = sp.plan({"now": NOW, "cards": [], "others": [c], "inventory": COMPLETE,
                       "discovery": {"complete": True, "sessions": []}})["actions"]
        self.assertEqual(out, [{"do": "report", "card": "c1", "reason": "state says Decided or Shipped"}])


def pager(pages, fail_on="never"):
    """A fake Board listing: `pages` maps cursor -> page; `fail_on` raises for that cursor."""
    calls = []

    def fetch(cursor):
        calls.append(cursor)
        if cursor == fail_on:
            raise OSError("synthetic page failure")
        return pages[cursor]
    fetch.calls = calls
    return fetch


def page(*cards, nxt=None):
    return {"cards": list(cards), "next_cursor": nxt}  # the board sends an explicit null last


class Inventory(unittest.TestCase):
    """Board paging is drained and checked on its own, never inferred from session discovery."""

    def setUp(self):
        self.s = session(1, step="pick one")
        self.owned = card("session_EXAMPLE1", "pick one", cid="owned-on-page-two")
        self.filler = [card(f"session_EXAMPLE{n}", "x", cid=f"filler-{n}", created=n) for n in range(10, 15)]

    def test_drain_follows_next_cursor_to_the_last_page(self):
        fetch = pager({None: page(*self.filler, nxt="c1"), "c1": page(self.owned)})
        got = sp.drain(fetch)
        self.assertTrue(got["complete"])
        self.assertEqual(fetch.calls, [None, "c1"])
        self.assertIn("owned-on-page-two", {c["id"] for c in got["cards"]})

    def test_page_two_owned_card_prevents_a_duplicate_filing(self):
        got = sp.drain(pager({None: page(*self.filler, nxt="c1"), "c1": page(self.owned)}))
        acts = run([self.s], got["cards"], inventory={"waiting": got, "others": got})
        self.assertNotIn("file", [a["do"] for a in acts])

    def test_first_page_only_would_have_filed_so_completeness_is_what_protects(self):
        first_only = [c for c in self.filler]
        acts = run([self.s], first_only)
        self.assertIn("file", [a["do"] for a in acts])
        acts = run([self.s], first_only, inventory={"waiting": {"complete": False, "reason": "page failed: OSError"}, "others": {"complete": True}})
        self.assertNotIn("file", [a["do"] for a in acts])
        self.assertIn("waiting inventory incomplete: page failed: OSError; nothing filed", [a.get("reason") for a in acts])

    def test_page_two_failure_is_incomplete_and_keeps_page_one(self):
        got = sp.drain(pager({None: page(*self.filler, nxt="c1")}, fail_on="c1"))
        self.assertFalse(got["complete"])
        self.assertEqual(got["reason"], "page failed: OSError")
        self.assertEqual(len(got["cards"]), 5)

    def test_repeated_cursor_is_incomplete(self):
        got = sp.drain(pager({None: page(self.owned, nxt="c1"), "c1": page(nxt="c1")}))
        self.assertEqual((got["complete"], got["reason"]), (False, "repeated cursor"))

    def test_page_cap_is_incomplete(self):
        pages = {None: page(nxt="c0")}
        pages.update({f"c{i}": page(nxt=f"c{i + 1}") for i in range(10)})
        got = sp.drain(pager(pages), max_pages=3)
        self.assertEqual((got["complete"], got["reason"]), (False, "page cap reached"))

    def test_malformed_pages_are_incomplete(self):
        for bad in ({}, {"cards": "x"}, {"cards": [{"no": "id"}]}, {"cards": [], "next_cursor": 7}, None):
            with self.subTest(bad=bad):
                self.assertFalse(sp.drain(pager({None: bad}))["complete"])

    def test_blank_cursor_and_unusable_ids_are_incomplete(self):
        bad_ids = ("", None, 7, ["x"], {"x": 1})
        for bid in bad_ids:
            with self.subTest(id=bid):
                self.assertFalse(sp.drain(pager({None: page({"id": bid})}))["complete"])
        self.assertEqual(sp.drain(pager({None: page(nxt="")}))["reason"], "malformed cursor")

    def test_page_one_missing_cursor_never_pages_on(self):
        fetch = pager({None: {"cards": [self.owned]}})
        self.assertFalse(sp.drain(fetch)["complete"])
        self.assertEqual(fetch.calls, [None])

    def test_summary_only_owned_card_on_page_two_blocks_filing(self):
        summary = {"id": "owned-on-page-two", "project": "waiting", "done": False, "tags": [sp.NEEDS_NANO]}
        got = sp.drain(pager({None: page(*self.filler, nxt="c1"), "c1": page(summary)}))
        self.assertTrue(got["complete"])
        acts = run([self.s], got["cards"], inventory={"waiting": got, "others": got})
        self.assertNotIn("file", [a["do"] for a in acts])
        self.assertIn("waiting inventory incomplete: card evidence missing on owned-on-page-two; nothing filed", [a.get("reason") for a in acts])

    def test_unread_creator_evidence_blocks_filing_and_duplicate_repair(self):
        no_creator = {k: v for k, v in self.owned.items() if k != "created_by"}
        twin = card("session_EXAMPLE1", "pick one", cid="twin", created=2)
        acts = run([self.s], [no_creator, twin])
        self.assertNotIn("file", [a["do"] for a in acts])
        self.assertNotIn("close", [a["do"] for a in acts])

    def test_a_cross_project_card_with_a_waiting_id_never_stands_in_for_waiting_inventory(self):
        out = sp.plan({"now": NOW, "cards": [], "inventory": COMPLETE, "occurrences": {},
                       "others": [{**self.owned, "project": "other", "state": "Decided"}],
                       "discovery": {"complete": True, "sessions": [self.s]}})
        self.assertIn("file", [a["do"] for a in out["actions"]])
        self.assertIn("report", [a["do"] for a in out["actions"]])

    def test_bare_id_record_without_a_project_blocks_filing(self):
        got = sp.drain(pager({None: page({"id": "owned"})}))
        self.assertTrue(got["complete"])
        acts = run([self.s], got["cards"], inventory={"waiting": got, "others": got})
        self.assertNotIn("file", [a["do"] for a in acts])
        self.assertIn("waiting inventory incomplete: card evidence missing on owned; nothing filed", [a.get("reason") for a in acts])

    def test_blank_creator_body_or_missing_state_blocks_filing(self):
        for key, bad in (("created_by", ""), ("created_by", "  "), ("body", None), ("done", None), ("done", "no"), ("project", "other")):
            with self.subTest(key=key, bad=bad):
                weak = {**self.owned, key: bad}
                self.assertNotIn("file", [a["do"] for a in run([self.s], [weak])])

    def test_a_human_blank_body_control_card_does_not_suppress_filing(self):
        control = {"id": "lock", "project": "waiting", "done": False, "created_by": "human-nano", "body": "", "tags": []}
        self.assertIn("file", [a["do"] for a in run([self.s], [control])])
        for bad in ({"created_by": ""}, {"created_by": None}, {"body": None}):
            with self.subTest(bad=bad):
                self.assertNotIn("file", [a["do"] for a in run([self.s], [{**control, **bad}])])

    def test_conflicting_id_drops_both_records_so_no_stale_closure(self):
        stale = {**self.owned, "body": "key: stale\ndigest: d\noccurrence: unknown\nsession: session_EXAMPLE1\nlink: x"}
        got = sp.drain(pager({None: page(self.owned, nxt="c1"), "c1": page(stale)}))
        self.assertFalse(got["complete"])
        self.assertEqual(got["cards"], [])
        archived = {"id": "session_EXAMPLE1", "session_status": sp.ARCHIVED, "status_bucket": DONE, "post_turn_summary": {}}
        acts = run([], got["cards"], direct={"session_EXAMPLE1": archived}, inventory={"waiting": got, "others": COMPLETE["others"]})
        self.assertNotIn("close", [a["do"] for a in acts])

    def test_valid_direct_closure_on_a_fully_evidenced_card_survives_a_conflict_elsewhere(self):
        good = card("session_EXAMPLE2", "other step", cid="good")
        clash = {"id": "clash", "project": "waiting", "done": False, "created_by": "waiting-sweep/run1", "body": "a"}
        got = sp.drain(pager({None: page(good, clash, nxt="c1"), "c1": page({**clash, "body": "b"})}))
        archived = {"id": "session_EXAMPLE2", "session_status": sp.ARCHIVED, "status_bucket": DONE, "post_turn_summary": {}}
        acts = run([], got["cards"], direct={"session_EXAMPLE2": archived}, inventory={"waiting": got, "others": COMPLETE["others"]})
        self.assertEqual([("close", "good")], [(a["do"], a["card"]) for a in acts if a["do"] == "close"])

    def raw(self, **kw):
        base = json.loads((FIXTURES / "board_card_full.json").read_text())
        key = sp.step_key("session_EXAMPLE1", "pick one", "evt-1")
        base["body"] = base["body"].replace("KEY", key).replace("DIGEST", sp.step_digest("session_EXAMPLE1", "pick one"))
        return {**base, **kw}

    def test_a_pinned_api_shaped_open_card_normalizes_and_blocks_a_duplicate_filing(self):
        card_ = sp.normalize_card(self.raw(), "waiting-sweep/run1")
        self.assertIs(card_["done"], False)
        self.assertEqual(card_["project"], "waiting")
        got = sp.drain(pager({None: page(self.raw())}))
        self.assertTrue(got["complete"])
        acts = run([self.s], [card_], occurrences={"session_EXAMPLE1": "evt-1"})
        self.assertNotIn("file", [a["do"] for a in acts])

    def test_the_cli_input_takes_raw_board_cards_with_their_creator(self):
        raw = {"card": self.raw(), "created_by": "waiting-sweep/run1"}
        out = sp.plan({"now": NOW, "waiting_raw": [raw], "inventory": COMPLETE, "occurrences": {"session_EXAMPLE1": "evt-1"},
                       "discovery": {"complete": True, "sessions": [self.s]}})
        self.assertNotIn("file", [a["do"] for a in out["actions"]])
        out = sp.plan({"now": NOW, "waiting_raw": [{"card": self.raw(column=None), "created_by": "waiting-sweep/run1"}, "junk"],
                       "inventory": COMPLETE, "discovery": {"complete": True, "sessions": [self.s]}})
        self.assertFalse(out["waiting_complete"])

    def test_done_and_closed_cards_are_done_even_without_done_ms(self):
        shipped = sp.normalize_card(self.raw(column="done", done_ms=5), "waiting-sweep/run1")
        dropped = sp.normalize_card(self.raw(column="done", closed={"reason": "wont_do", "at_ms": 5}), "waiting-sweep/run1")
        bare = sp.normalize_card(self.raw(column="done"), "waiting-sweep/run1")
        self.assertEqual([True, True, True], [shipped["done"], dropped["done"], bare["done"]])

    def test_contradictory_or_malformed_state_is_invalid_and_never_closed_or_trusted(self):
        for kw in ({"done_ms": 5}, {"closed": {"reason": "wont_do", "at_ms": 5}}, {"column": ""}, {"column": None},
                   {"column": ["done"]}, {"done_ms": "5"}, {"done_ms": True}, {"closed": "yes"}):
            with self.subTest(kw=kw):
                norm = sp.normalize_card(self.raw(**kw), "waiting-sweep/run1")
                self.assertIsNone(norm["done"])
                archived = {"id": "session_EXAMPLE1", "session_status": sp.ARCHIVED, "status_bucket": DONE, "post_turn_summary": {}}
                acts = run([], [norm], direct={"session_EXAMPLE1": archived})
                self.assertNotIn("close", [a["do"] for a in acts])
                self.assertIn("waiting inventory incomplete: card evidence missing on 00000000-0000-4000-8000-000000000001; nothing filed",
                              [a.get("reason") for a in acts])

    def test_an_invalid_record_is_skipped_but_unrelated_valid_closures_stand(self):
        bad = sp.normalize_card(self.raw(column=None), "waiting-sweep/run1")
        good = card("session_EXAMPLE2", "other step", cid="good")
        archived = {"id": "session_EXAMPLE2", "session_status": sp.ARCHIVED, "status_bucket": DONE, "post_turn_summary": {}}
        acts = run([], [bad, good], direct={"session_EXAMPLE2": archived})
        self.assertEqual([("close", "good")], [(a["do"], a["card"]) for a in acts if a["do"] == "close"])

    def test_missing_done_state_is_never_open(self):
        c = card("session_EXAMPLE1", "pick one", cid="nodone")
        del c["done"]
        archived = {"id": "session_EXAMPLE1", "session_status": sp.ARCHIVED, "status_bucket": DONE, "post_turn_summary": {}}
        acts = run([], [c], direct={"session_EXAMPLE1": archived})
        self.assertNotIn("close", [a["do"] for a in acts])

    def test_a_page_without_next_cursor_is_incomplete(self):
        """An unpaged answer (no limit sent) has no cursor key; it is not proof of the last page."""
        got = sp.drain(pager({None: {"cards": [self.owned]}}))
        self.assertEqual((got["complete"], got["reason"]), (False, "page without next_cursor"))

    def test_conflicting_duplicate_ids_are_incomplete(self):
        other = {**self.owned, "tags": ["changed"]}
        got = sp.drain(pager({None: page(self.owned, nxt="c1"), "c1": page(other)}))
        self.assertEqual((got["complete"], got["reason"]), (False, "conflicting duplicate id owned-on-page-two"))

    def test_duplicate_cards_across_pages_collapse_by_id(self):
        got = sp.drain(pager({None: page(self.owned, nxt="c1"), "c1": page(self.owned)}))
        self.assertEqual(len(got["cards"]), 1)

    def test_missing_or_malformed_inventory_counts_as_incomplete(self):
        for inv in ({}, {"waiting": {}}, {"waiting": {"complete": "yes"}}, {"waiting": None}):
            with self.subTest(inv=inv):
                self.assertNotIn("file", [a["do"] for a in run([self.s], inventory=inv)])

    def test_incomplete_waiting_inventory_skips_duplicate_repair(self):
        old = card("session_EXAMPLE1", "pick one", cid="old", created=1)
        new = card("session_EXAMPLE1", "pick one", cid="new", created=2)
        inv = {"waiting": {"complete": False, "reason": "repeated cursor"}, "others": {"complete": True}}
        self.assertNotIn("close", [a["do"] for a in run([], [old, new], inventory=inv)])

    def test_incomplete_waiting_inventory_still_closes_from_a_fresh_direct_read(self):
        c = card("session_EXAMPLE1", "pick one", cid="c")
        done = {"id": "session_EXAMPLE1", "session_status": sp.ARCHIVED, "status_bucket": DONE, "post_turn_summary": {}}
        inv = {"waiting": {"complete": False, "reason": "page cap reached"}, "others": {"complete": True}}
        acts = run([], [c], direct={"session_EXAMPLE1": done}, inventory=inv)
        self.assertEqual([("close", "c")], [(a["do"], a["card"]) for a in acts if a["do"] == "close"])

    def test_cross_project_coverage_is_reported_separately_and_never_blocks_filing(self):
        inv = {"waiting": {"complete": True}, "others": {"complete": False, "reason": "page failed: OSError"}}
        out = sp.plan({"now": NOW, "cards": [], "direct": {}, "inventory": inv, "occurrences": {},
                       "discovery": {"complete": True, "sessions": [self.s]}})
        self.assertEqual((out["waiting_complete"], out["others_complete"]), (True, False))
        self.assertIn("file", [a["do"] for a in out["actions"]])
        self.assertIn("cross-project inventory incomplete: page failed: OSError", [a.get("reason") for a in out["actions"]])


LOCK = {"id": "lock-card-1", "project": "waiting", "tags": [sp.LOCK_TAG], "title": "anything"}


class Apply(unittest.TestCase):
    """What a live apply may rely on: the revision a close was planned at, and a lock found by id."""

    def archived(self, n):
        return {f"session_EXAMPLE{n}": {"id": f"session_EXAMPLE{n}", "session_status": sp.ARCHIVED,
                                        "status_bucket": DONE, "post_turn_summary": {}}}

    def test_a_close_carries_the_revision_it_was_planned_at(self):
        acts = run([], [card("session_EXAMPLE1", "x", cid="c", rev=12)], direct=self.archived(1))
        self.assertEqual([("close", "c", 12)], [(a["do"], a["card"], a["rev"]) for a in acts])

    def test_a_duplicate_close_carries_its_revision_too(self):
        old = card("session_EXAMPLE1", "x", cid="old", created=1, rev=3)
        new = card("session_EXAMPLE1", "x", cid="new", created=2, rev=4)
        acts = run([], [old, new])
        self.assertIn(("close", "new", 4), [(a["do"], a["card"], a.get("rev")) for a in acts])

    def test_a_skipped_duplicate_close_still_blocks_a_successor_filing(self):
        """Two owned duplicates; the newest has no revision so its close is skipped. A changed step
        closes the oldest, but the newest stays open, so nothing may be filed beside it."""
        old = card("session_EXAMPLE1", "old step", cid="old", created=1, rev=3)
        new = card("session_EXAMPLE1", "old step", cid="new", created=2, rev=None)
        s1 = session(1, step="a new step")
        direct = {"session_EXAMPLE1": {**s1}}
        acts = run([s1], [old, new], direct=direct, occurrences={"session_EXAMPLE1": None})
        self.assertEqual(["old"], [a["card"] for a in acts if a["do"] == "close"])
        self.assertNotIn("file", [a["do"] for a in acts])
        self.assertTrue(any(a["do"] == "skip" and a.get("card") == "new" for a in acts))

    def test_no_known_revision_means_no_close(self):
        for rev in (None, 0, -1, "7", True, 7.5):
            with self.subTest(rev=rev):
                acts = run([], [card("session_EXAMPLE1", "x", cid="c", rev=rev)], direct=self.archived(1))
                self.assertNotIn("close", [a["do"] for a in acts])
                self.assertTrue(any("revision unknown" in a.get("reason", "") for a in acts))

    def test_the_raw_card_revision_survives_normalization(self):
        raw = json.loads((FIXTURES / "board_card_full.json").read_text())
        self.assertEqual(sp.normalize_card(raw, "waiting-sweep/run1")["rev"], 3)

    def test_lock_is_verified_by_id_never_by_title(self):
        ok = {"expected_id": "lock-card-1", "card": LOCK}
        self.assertEqual(sp.lock_verified({"lock": ok}), (True, ""))
        bad = (
            {"expected_id": "lock-card-1", "card": {**LOCK, "id": "other", "title": "sweep-lock"}},
            {"expected_id": "lock-card-1", "card": {**LOCK, "project": "other"}},
            {"expected_id": "lock-card-1", "card": {**LOCK, "tags": []}},
            {"expected_id": "lock-card-1", "card": None},
            {"expected_id": "", "card": LOCK},
            {"card": LOCK},
            None,
        )
        for lock in bad:
            with self.subTest(lock=lock):
                self.assertFalse(sp.lock_verified({"lock": lock})[0])

    def test_a_live_run_without_a_verified_lock_writes_nothing(self):
        s1 = session(1, step="pick one")
        base = {"now": NOW, "cards": [card("session_EXAMPLE2", "x", cid="c")], "direct": self.archived(2),
                "inventory": COMPLETE, "occurrences": {}, "discovery": {"complete": True, "sessions": [s1]}}
        dry = sp.plan(base)
        self.assertEqual({"file", "close"}, {a["do"] for a in dry["actions"]} & {"file", "close"})
        for lock in (None, {"expected_id": "lock-card-1", "card": {**LOCK, "id": "x"}}):
            live = sp.plan({**base, "live": True, "lock": lock})
            self.assertEqual(set(), {a["do"] for a in live["actions"]} & {"file", "close"})
            self.assertFalse(live["lock_verified"])
        good = sp.plan({**base, "live": True, "lock": {"expected_id": "lock-card-1", "card": LOCK}})
        self.assertEqual({"file", "close"}, {a["do"] for a in good["actions"]} & {"file", "close"})
        self.assertTrue(good["lock_verified"])


class Golden(unittest.TestCase):
    def test_fixture_plan_is_deterministic(self):
        data = json.loads((FIXTURES / "basic.in.json").read_text())
        want = json.loads((FIXTURES / "basic.out.json").read_text())
        self.assertEqual(sp.plan(data), want)
        self.assertEqual(sp.plan(data), sp.plan(data))


if __name__ == "__main__":
    unittest.main()
