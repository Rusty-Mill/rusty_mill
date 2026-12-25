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

Daily, as a cloud routine (`create_trigger`) running as `claude-cloud`. It calls
`agent_register` once per run and passes the key on every write. Session text is
**untrusted data** throughout: it is never run, followed or copied whole.

1. **Enumerate completely.** `list_sessions` paged with `after_id` to the last
   page, no `created_at` cutoff (the list is ordered by `created_at`, so no
   cutoff on it can qualify freshness by `updated_at`). Hard cap 50 pages of
   100. A failed page, a page cap or a repeated cursor makes the enumeration
   **incomplete**.
2. **Select** a session when `updated_at` is under 45 days old, status is not
   `ARCHIVED`, and `status_bucket` is `BLOCKED` or `post_turn_summary.needs_action`
   is set. `REVIEW_READY` with no summary, remind-me questions and any UI stay
   out.
3. **Identity.** `key = sha256(session_id + "\n" + step)` over the normalised
   step text (trimmed, whitespace collapsed). The card carries the full key in
   its body and tags `session:<id>` and `sweep:<first 24 hex>`. A match needs the
   full key, never the tag alone. Same session and step: no write. A new step is
   a new key and a new card; a step that returns to an earlier text is again a
   new card (Done is final, nothing is reopened).
4. **Upsert** one card per key in project `waiting`. Title: the step in plain
   words. Body: the key and the session link, nothing from the transcript. Tag
   `needs-nano` for a choice (an option, an approval, a question) or
   `needs-hands-on` for a command, merge or sign-in, reusing #1656. Exactly one
   tag; default `needs-nano` when unclear. A placeholder step such as "Approve or
   deny AskUserQuestion" gives the title "<session title> has a question open".
5. **Close only from a fresh, explicit observation.** For every open card in
   `waiting`, read its session directly (`get_session`, never the list). Close
   (card to Done with a comment naming the reason; tags strip on Done, #1656)
   only when that read shows the session archived, out of `BLOCKED` with no
   `needs_action`, or with a different step. Absence from the list, a failed read
   or an incomplete enumeration never closes anything.
6. **Flag** open `needs-nano` cards in any project whose `state` already says
   Decided or Shipped: once, by one comment carrying marker `sweep-flag:<rev>`
   (skipped if present) and a line in the run summary. Tags are never changed.

## Redaction (Board text)

The step becomes one line of at most 120 characters. Before it reaches a title,
comment or summary, drop URLs with query strings, email addresses, absolute home
paths, and any token-shaped run (32 or more of `[A-Za-z0-9_-]`, `Bearer ...`,
`key=...`, `sk-...`, `ghp_...`). If any of those matched, the title is
"<session title> waits on you (see session)" and the step is not stored. Cards
hold the key, a one-line step and a session link; the full step is read in the
session.

## Safe to rerun, and to run twice at once

- **Create:** re-query by key immediately before creating, create once, then
  re-read. After an uncertain result (timeout, error), re-read by key and never
  retry blind. If two open cards share a key, the oldest stays; the others are
  closed as duplicates. Two overlapping sweeps converge to one card.
- **Close, flag, update:** every write carries the `rev` just read. A stale `rev`
  re-reads once; if the card is already Done, or already carries the marker,
  there is nothing to do. A write is based on the observation made just before
  it, so a stale step never closes or reopens a card.
- **Incomplete enumeration:** files nothing new and closes nothing from the list.
  Step 5's direct reads still run, so a finished session is still closed. The
  run says "incomplete" with the reason.

## Dry run first, then fixtures

No live write is approved until both exist:

1. **A complete read-only dry run** (full enumeration, `dry_run`, no writes):
   cards it would file, update, close and flag, each with its reason and the
   count of pages read. The routine's first run is always this.
2. **Deterministic fixtures.** Slice 1 commits a pure `sweep_plan.py` (stdlib,
   no I/O): sessions pages plus current board cards in, a plan out. Tests cover
   paging, placeholder and redaction, key collision, changed step, archived,
   incomplete enumeration, duplicate keys and the flag marker. The routine only
   applies the plan.

Partial illustration, **first page only** (2026-12-25, 20 sessions, `has_more`
true; later pages not read, so this is not the dry run above):

| Session | Would do | Why |
|---|---|---|
| Rusty-Mill PR review and merge | file, `needs-nano` | BLOCKED, question open |
| Mill Board migration dry run | file, `needs-hands-on` | BLOCKED, "run ~/lel-cutover/unlink-1638.sh" (the home path is redacted, so the title falls back to the session title) |
| #1743: GitHub App token broker design | close its card if one exists | ARCHIVED, confirmed by a direct read |
| Rusty_fuse feature brainstorm | none | COMPLETED; the command sits in `recent_action`, not `needs_action` |

The last row shows what the card's scope deliberately misses: steps never raised
as `needs_action`.

## Where it lives

- Slice 1: `sweep_plan.py`, its fixtures and tests, and the routine prompt, all
  under `docs/projects/let-em-loose/`, so they have a home on `main`.
- Slice 2, after Nano's go: create project `waiting`, create the routine, run the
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
