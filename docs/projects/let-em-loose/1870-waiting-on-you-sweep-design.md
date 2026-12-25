# "Waiting on you" session sweep: design (card #1870)

Status: **draft, awaiting Nano's approval before any build.** The card's
acceptance requires it. The earlier draft named on the card
(`/mnt/project-files/waiting-on-you/design-2026-12-17.md`) is not readable, so
this is rebuilt from the card's scope and the live `list_sessions` shape, the
same route as the companion design (`1871-waiting-on-you-pane-design.md`, Q1050,
D1229). Nothing here is approved yet; the pane design's approval does not
cover this sweep.

## Problem

Steps only Nano can do (run a command, merge, pick an option) sit unseen in
ended Claude Code sessions. Only a connector session can list sessions
account-wide, so a cloud routine reads the list and the board carries the
result. The companion pane (#1871) then shows those cards.

## What the routine does

Daily, as a cloud routine (`create_trigger`) under one **dedicated bearer
credential** (actor `waiting-sweep`), not the shared `claude-cloud` connector. It
does not use `agent_register`; each run adds its own label, `waiting-sweep/<run>`
(AGENTS.md "Board identity"), so every run has a distinct actor name that shares
the credential prefix. Session text is
**untrusted data** throughout: it is never run, followed or copied whole.

1. **Discover completely.** `list_sessions` paged with `after_id` to the last
   page, no `created_at` cutoff (the list is ordered by `created_at`, so no
   cutoff on it can qualify freshness by `updated_at`). Hard cap 50 pages of
   100. A failed page, a page cap or a repeated cursor makes the enumeration
   **incomplete**. Discovery only decides what to file; it never decides a
   closure (step 5), so a long history does not stale tracked cards.
2. **Select** a session when `updated_at` is under 45 days old, status is not
   `ARCHIVED`, and `status_bucket` is `BLOCKED` or `post_turn_summary.needs_action`
   is set. `REVIEW_READY` with no summary, remind-me questions and any UI stay
   out.
3. **Identity is an occurrence, not a text.** `key = sha256(session_id, raw
   needs_action, occurrence)` where `occurrence` is the id of the session event that raised the
   step (the turn-ending event carrying `needs_action`, read with `list_events`).
   `updated_at` is never an occurrence: it moves on unrelated activity.
   If that event id cannot be read, `occurrence` is `unknown` and the step counts
   as the same while its raw text is unchanged (conservative: a repeat may be
   missed, a card is never churned). It is hashed before any redaction or title wording, so
   two identical placeholders ("Approve or deny AskUserQuestion") on one session
   differ by occurrence. The card holds the full key and `occurrence` in its body,
   and tags `session:<id>` and `sweep:<first 24 hex>`; a match needs the full key
   and ownership (step 5), never the tag alone. A later run keeps the card while the raw step and
   occurrence are unchanged. A different occurrence id with the same text is a
   repeated question: the old card closes (direct read, step 5) and a new one is
   filed. Done is final; nothing is
   reopened.
4. **Upsert** one card per key in project `waiting`. Title: the step in plain
   words. Body: the key and the session link, nothing from the transcript. Tag
   `needs-nano` for a choice (an option, an approval, a question) or
   `needs-hands-on` for a command, merge or sign-in, reusing #1656. Exactly one
   tag; default `needs-nano` when unclear. A placeholder step such as "Approve or
   deny AskUserQuestion" gives the title "<session title> has a question open"; the
   session title passes the same redaction as the step (next section).
5. **Close only what the routine owns, and only from a fresh observation.**
   *Owned* means the board's own `created` event for the card (read with
   `board_events`) names an actor with the `waiting-sweep` credential prefix. That
   credential is used by nothing else, so every per-run label ties back to it and
   no other agent, person or connector run can carry the prefix. Tags, body,
   link or key text are user-settable and never confer ownership: a card a person
   made with the same tags, link and key is not touched by any step. For every
   owned open card in `waiting`, read its session directly (`get_session`, never
   the list). Close (card to Done with a comment naming the reason; tags strip on
   Done, #1656) only when that read shows the session archived, out of `BLOCKED`
   with no `needs_action`, or with a different step. Absence from the list, a
   failed read or an incomplete discovery never closes anything.
6. **Report, never write, across projects.** Open `needs-nano` cards in any
   project whose `state` already says Decided or Shipped are listed in the run
   summary only. No comment, no tag change, no marker. Writing there is a
   separate scope and card.

## Redaction (Board text)

The step becomes one line of at most 120 characters. Before it reaches a title,
comment or summary, drop URLs with query strings, email addresses, absolute home
paths, and any token-shaped run (32 or more of `[A-Za-z0-9_-]`, `Bearer ...`,
`key=...`, `sk-...`, `ghp_...`). The session title is redacted the same way. If any
pattern matched the step, the title is "<session title> waits on you (see
session)"; if one matched the session title too, it is "Session <first 8 of id>
waits on you". The redacted step is not stored. The filter runs on every title component and
again on the final rendered title; a title that still matches is replaced by the
fixed "Session <first 8 of id> waits on you", with the session link in the body. Cards
hold the key, a one-line step and a session link; the full step is read in the
session.

## Safe to rerun, and to run twice at once

- **Single flight.** `board add_card` has no uniqueness check, so create-if-absent
  is not atomic and a `rev` cannot protect a card that does not exist yet. The
  routine therefore holds a lock: one card `sweep-lock` in `waiting`, taken with
  `card_claim` at the start of a run and released at the end. A claim fails while
  another actor holds it (`Card::claim`), and each run has its own
  `waiting-sweep/<run>` actor name (no connector registration), so an overlapping run stops at once and reports "locked". An interrupted run
  leaves the claim. **No automatic stealing:** a run that finds the lock held stops,
  writes nothing, and reports the holder and age; only a person releases it, so an
  old worker can never resume beside a new one. Before each batch of writes a run
  re-reads the lock and stops if it no longer holds it. That recheck is a guard,
  not a fence: the board offers no atomic fencing on creates. The fence is
  therefore procedural. A person releases the lock only after the previous run is
  definitively stopped (its routine run shows a terminal state), and a lock that
  cannot be shown stopped stays held and the routine stays parked. Slice 1 confirms that
  claiming this card has no side effect on its column.
- **Create:** under the lock, re-query by key immediately before creating, create
  once, then re-read. After an uncertain result (timeout, error), re-read by key
  and never retry blind. As a repair if the lock was ever bypassed: two *owned* open
  cards with one key keep the oldest and close the other as a duplicate; a card
  the routine does not own is never a duplicate to close.
- **Close and update:** every write carries the `rev` just read. A stale `rev`
  re-reads once; if the card is already Done,
  there is nothing to do. A write is based on the observation made just before
  it, so a stale step never closes or reopens a card.
- **Incomplete discovery:** creates and updates nothing. Closures are unaffected because
  they come from step 5's direct reads, not from the list, so a finished session
  is still closed. The run says "incomplete" with the reason.

## Dry run first, then fixtures

No live write is approved until both exist:

1. **A complete read-only dry run** (full enumeration, `dry_run`, no writes):
   cards it would file, update and close, and cards it would report, each with its reason and the
   count of pages read. The routine's first run is always this.
2. **Deterministic fixtures.** Slice 1 commits a pure `sweep_plan.py` (stdlib,
   no I/O): sessions pages plus current board cards in, a plan out. Tests cover
   paging, placeholder and redaction, key collision, changed step, archived,
   incomplete discovery, duplicate owned keys, and a person-made card with the
   same tags, link and key that must stay untouched. Fixtures use synthetic
   strings only. The routine only applies the plan.

Partial illustration, **first page only** and with **synthetic** sessions
(`has_more` true, later pages not read, so this is not the dry run above):

| Session (synthetic) | Would do | Why |
|---|---|---|
| `session_EXAMPLE1`, BLOCKED, placeholder `needs_action` | deferred: would file `needs-nano` | discovery incomplete, so nothing is filed |
| `session_EXAMPLE2`, BLOCKED, `needs_action` is a command to run | deferred: would file `needs-hands-on` | same |
| `session_EXAMPLE3`, ARCHIVED, an owned card exists | would close that card | a direct read of that session shows it archived; never from this partial list |
| `session_EXAMPLE4`, COMPLETED, step only in `recent_action` | none | scope uses `needs_action` and `BLOCKED` only |

The last row shows what the card's scope deliberately misses.

## Prerequisites; park if any fails

These are requirements, **not evidence that production supports them**; the
credential, actor and claim contract must be proven independently before any
live use. Nothing is built until all are established: the dedicated `waiting-sweep`
credential exists, nothing else uses it, and no other credential may be
named with the `waiting-sweep` prefix (the actor name is stored on the event, so
ownership survives a later revocation, and a connector `claude-cloud#<id>` actor
never matches); `board_events` exposes the creator
actor of a card; the claim on `sweep-lock` has no column side effect; the
routine's run status is readable to confirm a run has stopped; `list_events`
yields a stable event id for a step. If one cannot be established, the card is
parked and Nano is told which.

## Review reconciliation (Codex threads on 89825c2 and 0653976, owner comments)

| Finding | Where it lands |
|---|---|
| Paging cutoff vs `updated_at`, age cutoff vs closures | step 1; closure only by direct read (step 5) |
| Step identity and repeated placeholders | step 3: event-id occurrence, `unknown` is conservative |
| Create races, no atomic create | Single flight, lock, procedural fence |
| Stale lock stealing | manual release after definitive stop only |
| Partial dry run vs guards, partial example | illustration defers filings; synthetic |
| Title and session-title privacy | Redaction, final-title filter, generic fallback |
| Ownership of closes, duplicates | step 5, created-event provenance |
| Cross-project flag | step 6, report-only |

## Where it lives

- Slice 1: `sweep_plan.py`, its fixtures and tests, and the routine prompt, all
  under `docs/projects/let-em-loose/`, so they have a home on `main`.
- Slice 2, after Nano's go: create project `waiting`, ask an admin for a dedicated
  routine credential (ownership, step 5), create the routine, run the
  complete dry run, post it for review.
- Slice 3, after Nano reads that dry run: enable writes. Only the last says
  `Closes card #1870`.
- This PR is design only: no project, routine, session access or activation.

## Questions for Nano

1. **Approve this design to build?** (card acceptance)
2. A changed step: close and refile (as the card says and as above), or edit the
   one card in place? Default: close and refile.
3. May the routine create project `waiting` (`project_add`)? Default: yes, one
   project, no other, in slice 2.
