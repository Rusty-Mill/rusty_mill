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
`agent_register` once per run and passes the key on every write.

1. **Read** `list_sessions`, paging with `after_id` until a page is empty or all
   of it is older than 45 days. The list is ordered by `created_at`, so a
   session created earlier but updated within 45 days is missed (known limit).
2. **Keep** a session when `updated_at` is under 45 days old, status is not
   `ARCHIVED`, and `status_bucket` is `BLOCKED` or
   `post_turn_summary.needs_action` is set. `REVIEW_READY` with no summary,
   remind-me questions and any UI stay out.
3. **Upsert** one card per kept session in project `waiting`. Key: tag
   `session:<id>`. Title: the step in plain words (`needs_action`, else the
   `task_summary` lead); body: the session link. When `needs_action` is a
   placeholder such as "Approve or deny AskUserQuestion", the title is the
   session title plus "has a question open".
4. **Tag** `needs-nano` for a choice (an option, an approval, a question) or
   `needs-hands-on` for a command, merge or sign-in, reusing #1656. Exactly one
   tag. Default `needs-nano` when the step is unclear.
5. **Close** (card to Done with a comment naming the reason; the tag strips on
   Done, #1656) when the session is archived, leaves `BLOCKED` with no
   `needs_action`, or its step changes. A changed step closes the old card and
   files a new one, so the history reads as steps; tag `step:<hash8>` makes the
   upsert a no-op while the step is unchanged.
6. **Flag** open `needs-nano` cards in any project whose `state` already says
   Decided or Shipped. Reported in the run summary and one comment on the card;
   tags are never changed.

## Safe to rerun

- Same session and same step: no write. Running twice files no duplicates.
- A refresh is **whole or nothing**: if any page failed or paging was cut off,
  the routine files and updates what it saw but closes nothing, and says so.
  An unseen session is never read as a finished one.
- A stale `rev` on a card re-reads once and never retries a write blindly.

## Dry run first

The routine's first run, and any run with `dry_run`, makes no writes and prints
the plan: cards it would file, update, close and flag, each with its reason.
Real writes start only when Nano reads a dry run and says go.

Dry run against the first page of the live list (2026-12-25, 20 of more
sessions; later pages not read):

| Session | Would do | Why |
|---|---|---|
| Rusty-Mill PR review and merge | file, `needs-nano` | BLOCKED, question open |
| Mill Board migration dry run | file, `needs-hands-on` | BLOCKED, "run ~/lel-cutover/unlink-1638.sh" |
| #1743: GitHub App token broker design | none (close if a card exists) | ARCHIVED; its needs_action does not count |
| Rusty_fuse feature brainstorm | none | COMPLETED; the command sits in `recent_action`, not `needs_action` |

The last row shows what the card's scope deliberately misses: steps that were
never raised as `needs_action`.

## Where it lives

- No new code in the board. The routine prompt and the `waiting` project use
  tools that exist (`list_sessions`, `board_list`, `card_add`, `card_update`,
  `card_move`, `card_comment`). The prompt is committed under
  `docs/projects/let-em-loose/` so it has a home on `main`.
- Cards carry the session title, one step line and a link, nothing from the
  transcript.
- Slices: 1. create project `waiting`, commit the routine prompt, run once as a
  dry run; 2. after Nano's go, enable writes. Only the last says
  `Closes card #1870`.

## Questions for Nano

1. **Approve this design to build?** (card acceptance)
2. A changed step: close and refile (as the card says and as above), or edit the
   one card in place? Default: close and refile.
3. May the routine create project `waiting` (`project_add`)? Default: yes, one
   project, no other.
