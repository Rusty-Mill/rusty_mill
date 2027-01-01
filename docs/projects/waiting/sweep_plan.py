"""Pure planner for the waiting-on-you session sweep (card #1870).

No I/O. `plan(data)` takes what the routine read (sessions, direct session reads, board
cards) and returns the actions it may take. Design: docs/projects/let-em-loose/
1870-waiting-on-you-sweep-design.md. CLI: `python3 sweep_plan.py < in.json > out.json`.
"""
from __future__ import annotations

import hashlib
import json
import re
import sys
from datetime import datetime, timedelta, timezone
from typing import Any, Callable

OWNER_PREFIX = "waiting-sweep"
MAX_AGE = timedelta(days=45)
MAX_PAGES = 50
LOCK_TAG = "sweep-lock"
DONE_COLUMN = "done"  # `Column::DONE` in domain.rs
STEP_MAX = 120
NEEDS_NANO, NEEDS_HANDS = "needs-nano", "needs-hands-on"
ARCHIVED = "SESSION_STATUS_ARCHIVED"
BUCKET_BLOCKED = "SESSION_STATUS_BUCKET_BLOCKED"
KNOWN_BUCKETS = frozenset(f"SESSION_STATUS_BUCKET_{b}" for b in ("BLOCKED", "COMPLETED", "REVIEW_READY"))
MISSING = "evidence missing or contradictory"

_PLACEHOLDER = re.compile(r"askuserquestion|^approve or deny\b", re.I)
_HANDS_ON = re.compile(r"\b(run|merge|sign[ -]?in|log ?in|install|restart|deploy|execute|paste)\b|`", re.I)
_DONE_STATE = re.compile(r"\b(decided|shipped)\b", re.I)
_UNSAFE = [
    re.compile(p, re.I)
    for p in (
        r"https?://\S*\?\S*",
        r"[\w.+-]+@[\w-]+\.[\w.-]+",
        r"(~|/home/\w+|/Users/\w+|[A-Za-z]:\\Users\\\w+)[/\\]?\S*",
        r"[A-Za-z0-9_\-]{32,}",
        r"\bbearer\s+\S+",
        r"\b(sk|ghp|gho|xox[bp])[-_][A-Za-z0-9_\-]{8,}",
        r"\w*(key|token|secret|password)\s*[=:]\s*\S+",
    )
]


def hand(actor: str) -> str:
    """The credential behind an actor name (`name/label` or `name#id`), as the board does."""
    return re.split(r"[/#]", actor, maxsplit=1)[0]


def step_digest(session_id: str, step: str) -> str:
    """Digest of the raw step text for one session; what 'the same step' means."""
    return hashlib.sha256(f"{session_id}\n{step}".encode()).hexdigest()


def step_key(session_id: str, step: str, occurrence: str | None) -> str:
    """Full identity of one waiting step: the raw text plus the event that raised it."""
    raw = "\n".join((session_id, step, occurrence or "unknown"))
    return hashlib.sha256(raw.encode()).hexdigest()


def unsafe(text: str) -> bool:
    """True when `text` holds anything the redaction rules drop (URLs with queries, emails,
    home paths, token-shaped runs)."""
    return any(p.search(text) for p in _UNSAFE)


def normalize(text: str) -> str:
    """Collapse whitespace; never cuts, so redaction sees the whole text."""
    return " ".join(text.split())


def one_line(text: str) -> str:
    """Collapse whitespace and cut to the step limit."""
    return normalize(text)[:STEP_MAX]


def render_title(session_id: str, session_title: str, step: str) -> str:
    """A Board title that never carries unsafe text (design, "Redaction"). The unsafe check
    runs on the complete text before any cut, and again on the rendered title."""
    generic = f"Session {session_id[-8:]} waits on you"
    title_full = normalize(session_title)
    if not title_full or unsafe(title_full):
        return generic
    title = title_full[:STEP_MAX]
    step_full = normalize(step)
    if not step_full or unsafe(step_full):
        out = f"{title} waits on you (see session)"
    elif _PLACEHOLDER.search(step_full):
        out = f"{title} has a question open"
    else:
        out = step_full[:STEP_MAX]
    return generic if unsafe(out) else out


def classify(step: str) -> str:
    """`needs-hands-on` for a command, merge or sign-in; else `needs-nano` (the default)."""
    if _PLACEHOLDER.search(step):
        return NEEDS_NANO
    return NEEDS_HANDS if _HANDS_ON.search(step) else NEEDS_NANO


def _time(value: str) -> datetime:
    return datetime.fromisoformat(value.replace("Z", "+00:00")).astimezone(timezone.utc)


def _step(session: dict[str, Any]) -> str:
    return str((session.get("post_turn_summary") or {}).get("needs_action") or "")


def waiting(session: dict[str, Any]) -> bool:
    """A session that is not archived and is BLOCKED or carries a needs_action."""
    if session.get("session_status") == ARCHIVED:
        return False
    return session.get("status_bucket") == "SESSION_STATUS_BUCKET_BLOCKED" or bool(_step(session))


def _selected(session: dict[str, Any], now: datetime) -> bool:
    return waiting(session) and now - _time(session["updated_at"]) < MAX_AGE


def _card_key(card: dict[str, Any]) -> str | None:
    match = re.search(r"^key: ([0-9a-f]{64})$", card.get("body", ""), re.M)
    return match.group(1) if match else None


def _card_session(card: dict[str, Any]) -> str | None:
    match = re.search(r"^session: (\S+)$", card.get("body", ""), re.M)
    return match.group(1) if match else None


def _card_digest(card: dict[str, Any]) -> str | None:
    match = re.search(r"^digest: ([0-9a-f]{64})$", card.get("body", ""), re.M)
    return match.group(1) if match else None


def _card_occurrence(card: dict[str, Any]) -> str | None:
    """The event id stored on the card, or None when it was `unknown`."""
    match = re.search(r"^occurrence: (\S+)$", card.get("body", ""), re.M)
    return match.group(1) if match and match.group(1) != "unknown" else None


def _text(value: Any) -> bool:
    return isinstance(value, str) and bool(value.strip())


def _valid(c: Any) -> bool:
    """A fully evidenced `waiting` card: this project, a usable id, an explicit boolean `done`, a
    body (an empty one is real: a human's control card) and a nonblank creator. Only such a
    record may take part in any closure or write."""
    return (isinstance(c, dict) and c.get("project") == "waiting" and _ident(c.get("id"))
            and isinstance(c.get("done"), bool) and isinstance(c.get("body"), str) and _text(c.get("created_by")))


def normalize_card(raw: Any, created_by: Any) -> dict[str, Any]:
    """The planner's card from one raw `board_list` full-view card (`api.rs` `CardOut`, which flattens
    `domain.rs` `Card`) and its creator from the `created` event. Open or done comes only from the
    stored column: `done` is true for the Done column (a dropped card has `closed` and no `done_ms`),
    false for any other column with neither `done_ms` nor `closed` set. A card that says otherwise,
    or has an unreadable column, gets `done: None` and so fails `_valid`."""
    r = raw if isinstance(raw, dict) else {}
    column, done_ms, closed = r.get("column"), r.get("done_ms"), r.get("closed")
    stamp_ok = done_ms is None or (isinstance(done_ms, int) and not isinstance(done_ms, bool))
    done: bool | None = None
    if _ident(column) and stamp_ok and (closed is None or isinstance(closed, dict)):
        marked = done_ms is not None or closed is not None
        done = True if column == DONE_COLUMN else (None if marked else False)
    tags = r.get("tags")
    return {
        "id": r.get("id"), "project": r.get("project"), "body": r.get("body"),
        "tags": tags if isinstance(tags, list) else [], "state": r.get("state", ""),
        "created_ms": r.get("created_ms"), "created_by": created_by, "done": done, "rev": r.get("rev"),
    }


def _closing(card: dict[str, Any], reason: str) -> dict[str, Any]:
    """A close of one owned card at the revision the plan was made from. The Board's `card_move`
    is the revision-fenced way to Done (`if_rev`); it has no note, so the routine files `reason`
    as a comment after it. No known revision, no close."""
    rev = card.get("rev")
    if isinstance(rev, int) and not isinstance(rev, bool) and rev > 0:
        return {"do": "close", "card": card["id"], "rev": rev, "reason": reason}
    return {"do": "skip", "card": card["id"], "reason": f"card revision unknown; not closed ({reason})"}


def lock_verified(data: dict[str, Any]) -> tuple[bool, str]:
    """Whether the lock card is the one configured by id: `lock` is `{"expected_id", "card"}`, with
    the raw card read by that id. Never found or matched by title."""
    lock = data.get("lock")
    if not isinstance(lock, dict) or not _ident(lock.get("expected_id")):
        return False, "no lock card configured"
    card = lock.get("card")
    if not isinstance(card, dict) or card.get("id") != lock["expected_id"]:
        return False, "lock card id does not match the configured id"
    if card.get("project") != "waiting" or LOCK_TAG not in (card.get("tags") if isinstance(card.get("tags"), list) else []):
        return False, "lock card is not a sweep-lock card in project waiting"
    return True, ""


def _owned_open(cards: list[dict[str, Any]], prefix: str) -> list[dict[str, Any]]:
    """Open cards in `waiting` whose own created event names the routine's credential. A record
    that is not fully evidenced is never eligible, for closure or anything else."""
    return [
        c for c in cards
        if _valid(c) and not c["done"]
        and hand(c["created_by"]) == prefix and _card_key(c) and _card_session(c)
        and _card_digest(c)
    ]


def drain(fetch: Callable[[str | None], Any], max_pages: int = MAX_PAGES) -> dict[str, Any]:
    """Drain a paged Board listing. `fetch(cursor)` returns `{"cards": [...], "next_cursor": str|None}`
    and may raise. Returns `{"cards", "complete", "reason"}`; a failed or malformed page, a repeated
    cursor or the page cap makes it incomplete, never "the rest is absent"."""
    cards: dict[str, dict[str, Any]] = {}
    seen: set[str] = set()
    cursor: str | None = None
    for _ in range(max_pages):
        try:
            page = fetch(cursor)
        except Exception as exc:  # the reason is reported, and the inventory is marked incomplete
            return _partial(cards, f"page failed: {type(exc).__name__}")
        batch = page.get("cards") if isinstance(page, dict) else None
        if not isinstance(batch, list) or not all(isinstance(c, dict) and _ident(c.get("id")) for c in batch):
            return _partial(cards, "malformed page")
        if "next_cursor" not in page:  # the board sends an explicit null on the last page
            return _partial(cards, "page without next_cursor")
        nxt = page["next_cursor"]
        if nxt is not None and not _ident(nxt):
            return _partial(cards, "malformed cursor")
        for c in batch:
            if cards.setdefault(c["id"], c) != c:
                del cards[c["id"]]  # ambiguous evidence is never used, not even the first record
                return _partial(cards, f"conflicting duplicate id {c['id']}")
        if nxt is None:
            return {"cards": list(cards.values()), "complete": True, "reason": ""}
        if nxt in seen:
            return _partial(cards, "repeated cursor")
        seen.add(nxt)
        cursor = nxt
    return _partial(cards, "page cap reached")


def _ident(value: Any) -> bool:
    """A usable id or cursor: a nonempty string (never a list or dict, which cannot index)."""
    return isinstance(value, str) and bool(value)


def _partial(cards: dict[str, dict[str, Any]], reason: str) -> dict[str, Any]:
    return {"cards": list(cards.values()), "complete": False, "reason": reason}


def _inventory(data: dict[str, Any], name: str) -> tuple[bool, str]:
    """Whether a Board listing was read to its end. Absent or malformed means not complete."""
    inv = data.get("inventory", {})
    entry = inv.get(name) if isinstance(inv, dict) else None
    if isinstance(entry, dict) and entry.get("complete") is True:
        return True, ""
    reason = entry.get("reason") if isinstance(entry, dict) else None
    return False, str(reason or "not read")


def _evidence_gap(cards: list[dict[str, Any]]) -> str | None:
    """The id of the first card of the `waiting` listing that is not fully evidenced, else None.
    Such a record cannot show a card absent, so the inventory is incomplete."""
    for c in cards:
        if not _valid(c):
            return str(c.get("id")) if isinstance(c, dict) else "?"
    return None


def observe(read: Any, session_id: str) -> tuple[str, str] | str:
    """What a direct read positively shows: `("archived", "")`, `("blocked", step)` or
    `("settled", step)`, with the step taken only from an explicit `post_turn_summary`; else
    the reason it is not evidence. A missing, null or malformed summary is never an empty
    step, so a partial read never closes a card."""
    if not isinstance(read, dict) or read.get("id") != session_id:
        return MISSING
    if read.get("session_status") == ARCHIVED:
        return ("archived", "")
    bucket = read.get("status_bucket")
    if bucket not in KNOWN_BUCKETS:
        return MISSING
    summary = read.get("post_turn_summary")
    if not isinstance(summary, dict):
        return "summary evidence missing"
    action = summary.get("needs_action", "")  # an absent field is an explicit empty step
    if not isinstance(action, str):  # a present null or other type is not evidence
        return "summary evidence malformed"
    return ("blocked" if bucket == BUCKET_BLOCKED else "settled", action)


def _latest(sessions: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """One entry per session id from paged discovery, the most recently updated."""
    best: dict[str, dict[str, Any]] = {}
    for s in sessions:
        if s["id"] not in best or _time(s["updated_at"]) > _time(best[s["id"]]["updated_at"]):
            best[s["id"]] = s
    return list(best.values())


def _disagrees(read: Any, session: dict[str, Any], occurrence: str | None) -> str | None:
    """Why fresh direct evidence forbids filing the discovery snapshot, else None."""
    obs = observe(read, session["id"])
    if isinstance(obs, str):
        return None
    kind, step = obs
    if kind == "archived" or (kind == "settled" and not step):
        return "direct read says the session is finished"
    if step_digest(session["id"], step) != step_digest(session["id"], _step(session)):
        return "discovery and direct read disagree on the step"
    now = read.get("occurrence")
    if now and occurrence and now != occurrence:
        return "discovery and direct read disagree on the event"
    return None


def _close_reason(obs: tuple[str, str], read: dict[str, Any], card: dict[str, Any], session_id: str) -> str | None:
    """Why a positive direct observation says the card is finished. A blocked session with no
    step in its summary keeps the card. A repeated question needs both event ids known and
    different; an unknown id on either side never churns the card."""
    kind, step = obs
    if kind == "archived" or (kind == "settled" and not step):
        return "session archived or no longer waiting"
    if not step:
        return None
    if step_digest(session_id, step) != _card_digest(card):
        return "step changed"
    was, now = _card_occurrence(card), read.get("occurrence")
    if was and now and was != now:
        return "repeated question"
    return None


def plan(data: dict[str, Any]) -> dict[str, Any]:
    """The actions for one run. Closures come only from `direct` reads. Filing needs complete
    session discovery and a complete read of the `waiting` cards (`inventory.waiting`); a partial
    read also stops duplicate repair, since the older twin may be on an unread page. Cross-project
    coverage (`inventory.others`) only qualifies the report-only lines, which come from their own
    `others` list and can never overwrite or stand in for a `waiting` card."""
    prefix = data.get("owner_prefix", OWNER_PREFIX)
    now = _time(data["now"])
    cards: list[dict[str, Any]] = data.get("cards", []) + [
        normalize_card(item.get("card"), item.get("created_by")) if isinstance(item, dict) else normalize_card(None, None)
        for item in data.get("waiting_raw", [])
    ]
    discovery = data.get("discovery", {})
    complete = bool(discovery.get("complete"))
    direct: dict[str, Any] = data.get("direct", {})
    occurrences: dict[str, str | None] = data.get("occurrences", {})
    waiting_ok, waiting_why = _inventory(data, "waiting")
    gap = _evidence_gap(cards) if waiting_ok else None
    if gap:
        waiting_ok, waiting_why = False, f"card evidence missing on {gap}"
    others_ok, others_why = _inventory(data, "others")
    owned = _owned_open(cards, prefix)
    actions: list[dict[str, Any]] = []

    seen: dict[str, dict[str, Any]] = {}
    for card in sorted(owned, key=lambda c: c.get("created_ms", 0)):
        key = _card_key(card) or ""
        if not waiting_ok:
            break
        if key in seen:
            actions.append(_closing(card, "duplicate"))
        else:
            seen[key] = card

    closed = {a["card"] for a in actions if a["do"] == "close"}  # a skipped close leaves the card open
    for card in owned:
        if card["id"] in closed:
            continue
        sid = _card_session(card) or ""
        read = direct.get(sid)
        if read is None:
            actions.append({"do": "skip", "card": card["id"], "reason": "session not read"})
            continue
        obs = observe(read, sid)
        if isinstance(obs, str):
            actions.append({"do": "skip", "card": card["id"], "reason": obs})
            continue
        reason = _close_reason(obs, read, card, sid)
        if reason:
            act = _closing(card, reason)
            actions.append(act)
            if act["do"] == "close":
                closed.add(card["id"])
        elif obs[0] == "blocked" and not obs[1]:
            actions.append({"do": "skip", "card": card["id"], "reason": "blocked with no step in the summary: card kept"})

    if not complete:
        actions.append({"do": "skip", "reason": "discovery incomplete: " + str(discovery.get("reason", "unknown"))})
    if not waiting_ok:
        actions.append({"do": "skip", "reason": f"waiting inventory incomplete: {waiting_why}; nothing filed"})
    if not others_ok:
        actions.append({"do": "skip", "reason": f"cross-project inventory incomplete: {others_why}"})
    closed_keys = {_card_key(c) for c in owned if c["id"] in closed}
    for session in _latest(discovery.get("sessions", [])) if complete and waiting_ok else []:
        if not _selected(session, now):
            continue
        sid, step = session["id"], _step(session)
        if any(_card_session(c) == sid and c["id"] not in closed for c in owned):
            continue
        occurrence = occurrences.get(sid)
        key = step_key(sid, step, occurrence)
        why = _disagrees(direct.get(sid), session, occurrence)
        if why or key in closed_keys:
            actions.append({"do": "skip", "session": sid, "reason": why or "that step was closed in this plan"})
            continue
        actions.append({
            "do": "file", "session": sid, "key": key,
            "title": render_title(sid, session.get("title", ""), step),
            "tag": classify(step), "project": "waiting",
            "body": (
                f"key: {key}\ndigest: {step_digest(sid, step)}\n"
                f"occurrence: {occurrence or 'unknown'}\nsession: {sid}\n"
                f"link: https://claude.ai/code/{sid}"
            ),
        })

    for card in data.get("others", []):
        if card.get("done") or NEEDS_NANO not in card.get("tags", []):
            continue
        if _DONE_STATE.search(card.get("state", "")):
            actions.append({"do": "report", "card": card["id"], "reason": "state says Decided or Shipped"})
    locked, lock_why = lock_verified(data)
    if data.get("live") and not locked:  # a live run writes only under its verified lock
        actions = [a for a in actions if a["do"] not in ("file", "close")]
        actions.append({"do": "skip", "reason": f"live run without a verified lock: {lock_why}; nothing written"})
    return {"complete": complete, "waiting_complete": waiting_ok, "others_complete": others_ok,
            "lock_verified": locked, "actions": actions}


if __name__ == "__main__":
    json.dump(plan(json.load(sys.stdin)), sys.stdout, indent=2, sort_keys=True)
    print()
