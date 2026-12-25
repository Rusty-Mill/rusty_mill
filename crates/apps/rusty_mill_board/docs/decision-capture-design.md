# Approving a decision writes it to remind-me: design for card #1877

Status: **draft, awaiting Nano's approval. Nothing is built before that.**
Source: capture plan D1167 part 4 (Nano, 2026-12-18). Builds on `log-refs-design.md` (#1711: cards cite
log numbers) and #1766 (one owner per fact: remind-me owns decisions). Rules for the log row are
AGENTS.md "Decisions and questions" and D1161 (what counts as his words).

## Problem

A decision Nano makes on the board is lost to the log unless someone retypes it. The board should write
the row once, with his words, and keep only the returned number on the card.

## Which board actions write a row

Only an action that carries Nano's own words and settles a choice. Gate moves do not: a merge, a
Backlog to Ready move or a budget extension is recorded by the board's own event, the PR or the BBP
log, and a row for each would flood the log.

| Action | Row? | Words stored |
|---|---|---|
| Inbox `Choose` (taste call) | yes | the choice and the candidate's title |
| Inbox `Refine` (clarified intent) | yes | his `note` |
| Inbox `Reject` with a `reason` | yes | his `reason` |
| Inbox `Approve`, `Reject` without reason | no | n/a |
| Decision card answered on the board (a `decision` comment he writes on a card) | yes | the comment text |
| `card_approve` gates, `approval_issue` receipts | no | n/a |

Open question 1 asks whether to widen or narrow this list.

## Who the writer is, and `stated`

`tag: stated` only when the actor is Nano himself: a signed-in credential of his own, never a
connector, a named role or an agent. This is the test `card_approve` already applies to the owner's
confirmation (`signed_in && admin`), and it is D1161's "approval made under his own human board
identity". The board is the writer; the row's `source` names the board event, so the claim is
checkable.

**Agent-made approval** (an agent calls `card_approve` or files an inbox action with `verbatim` and
`source` from a conversation): D1161 makes that a pointer, never proof. So it writes **no decision
row**. It files a pending capture on the card (same pattern as the proxy's pending merge approval).
When Nano confirms on the board under his own identity, the confirmation writes the `stated` row. If
he never does, the card shows "decision not logged" and nothing is invented. The agent's `verbatim`
and `source` are kept in the pending entry as the pointer to follow.

## The row

`POST` to remind-me's memory route, one row per capture:

- `memory_type: decision`, `category: fact`.
- `content`: his words, verbatim, capped at 2 KiB; nothing paraphrased.
- `project`: the remind-me project mapped from the card's board project (open question 2).
- `tags`: `mill-board`, `card:<number>`.
- `metadata.decision_ref: "next"` (remind-me assigns the number; the board never picks one).
- `metadata.tag: "stated"`.
- `metadata.source`: `mill-board:card/<number>#<event id>` plus his identity.
- `metadata.rationale`: the card's `why`, capped at 1 KiB.
- `metadata.answers`: the question refs among the card's `log_refs` that this action answers
  (the card's `Q` refs only if the action is on a card whose open question it resolves).
- `metadata.idempotency_key`: `mill-board:<card number>:<event id>`.

The board then appends the returned `D<number>` to the card's `log_refs` through the existing
`card_update` path, so it shows in `card_get` with its live status. It does not copy the text back.

## Failure handling: retry, no double write

1. The approval itself commits first, with a capture entry `{key, content, rationale, state: queued}`
   on the card (card data, no SQLite schema change, ADR-0007). A remind-me outage never blocks him.
2. A background pass (same loop shape as the 60 s log refresh) sends queued entries, oldest first,
   with the key, a 2 s timeout and backoff (1 min, doubling, cap 1 h).
3. **No double write:** before each retry the board looks the key up in remind-me
   (`GET /api/memories?tags=...`, matched on `metadata.idempotency_key`). Found: adopt that number,
   do not post. Absent: post. This holds even if the first POST succeeded and the answer was lost.
   If remind-me dedupes on the key itself, the lookup is redundant but harmless (open question 3).
4. A `4xx` other than 429 (unregistered project, bad shape) is not retried: the entry becomes
   `refused` with remind-me's reason, shown on the card, and a `blocker` comment is added once.
5. A queued entry older than 7 days shows on `board_stale`. Entries are kept until logged or refused.

## The REST call and token

- Reuses `--remind-me-url` and its https-or-loopback rule from `logref.rs`.
- A second token, `--remind-me-write-token-env`, separate from the read token. It is read from the
  environment, never logged, never sent over plain http to a non-loopback host. Without it the board
  refuses to queue captures and says so (the approval still works).
- Prefer a write-only token scoped to creating decision rows, if remind-me can issue one.
- `RemindMeLog` stays read-only. A small `DecisionSink` port (`fn write(&Capture) -> Result<LogRef>`)
  has the REST adapter and an in-memory fake, so the domain stays free of I/O. No abstraction before
  two call sites: the inbox and the decision comment are the two.

## Slices (each its own PR, after approval)

1. `Capture` type, queue on the card, actor test for `stated`, pending entry for agent approvals.
2. `DecisionSink` port, REST adapter, token flag, lookup-before-retry, fake; tests for outage, lost
   answer, duplicate delivery, `4xx`, wrong actor.
3. Wire inbox actions and the decision comment; append the number to `log_refs`.
4. Card view line: queued, logged D-number, refused with reason.

## Questions for Nano

1. **Which actions write a row?** Recommend the list above (words-bearing choices only).
2. **Project mapping.** remind-me refuses unregistered projects. Recommend a small map in board
   settings (board project to remind-me project), refusing capture for a project with no entry.
3. **Idempotency.** Does remind-me dedupe on `metadata.idempotency_key`? Unknown; the design works
   either way through lookup-before-retry. Recommend asking the remind-me owner to add it later.
4. **Agent approvals.** Recommend pending until he confirms (above) over writing a `default` row.

## Out of scope

Flagging answered questions and superseded decisions on cards (the reconciler, #1766), the inbox read
grant (#1872), migrating old `decision` comments.
