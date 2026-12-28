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

`tag: stated` only when the actor is Nano himself under his own human board identity (D1161). The
test is the credential **kind**, not a role. **Prerequisite for slice 1:** the board cannot tell this
yet. The transport's `Identity` carries no owner marker, and `owner_authority.rs` is an inert model
(private module, no transport, key discovery or production caller). Until an owner credential is
authenticated, nothing is `stated`. `role: admin` plus "signed in" is **not** enough: a
connector-admin, a named admin role or an agent's admin token must never produce `stated`, so the
capture does not reuse `card_approve`'s `signed_in && admin` shortcut. Required tests: connector with
admin, named actor with admin, agent with admin, and a non-owner signed-in admin each yield no
`stated` row (they queue a pending pointer or are refused); only the owner identity yields one.
The board is the writer; the row's `source` names the board event, so the claim is checkable.

**Agent-made approval** (an agent files an approval with `verbatim` and `source` from a conversation):
D1161 makes that a pointer, never proof, so it writes **no decision row on its own**. It files a
pending capture holding the pointer. Nano need not repeat the answer on the board: the pointer is
**verified against the original** (his message by id in the Claude app or claude.ai, a decision-card
tap record, or a relay the server marks as his) through the existing canonical authority, and the
words are taken from that original, never from the agent's `verbatim`. Verified: the `stated` row is
written with the original's pointer in `source`. Not verifiable or not matching: the entry stays
pending and the card shows "decision not logged"; nothing is invented. A confirmation on the board
under his own identity is the fallback path, not the required one.

## The row

`POST` to remind-me's memory route, one row per capture:

- `memory_type: decision`, `category: fact`.
- `content`: his words, verbatim and with their provenance. Over 2 KiB the capture is **rejected**
  with a visible reason, or, if he chooses, stored with an explicit `truncated: true` and the original's
  pointer; it is never cut silently or labelled `verbatim` when cut.
- `project`: the remind-me project mapped from the card's board project (open question 2).
- `tags`: `mill-board`, `card:<number>`.
- `metadata.decision_ref: "next"` (remind-me assigns the number; the board never picks one).
- `metadata.tag: "stated"`.
- `metadata.source`: the **canonical original-source provenance**, the same for every capture of one
  answer: where he said it (his message id, tap record id, or the board comment id) and his identity.
  It is never the capture event.
- `metadata.capture`: the capture-event provenance, kept separate: `mill-board:card/<number>#<event id>`
  and which path reported it (external pointer or board confirmation). Not part of the payload hash.
- `metadata.rationale`: the card's `why`, capped at 1 KiB.
- `metadata.answers`: bound to the **exact question the action settles**, never "any open question on
  the card". The action names its question: the inbox escalation id for inbox actions, or the `Q`
  ref the decision comment `resolves`. The board maps that to one `Q` ref in the card's `log_refs`.
  Zero or several candidates: `answers` is left empty and the capture notes it; the board does not
  guess.
- `metadata.original_id`: the **canonical identity of the original answer**: his Claude message id, a
  decision-card tap record id, or the board comment id for an answer given on the board. It is the
  same value whichever path captures it (agent pointer verified externally, or his confirmation on the
  board), so one answer maps to one decision however many sources report it.
- `metadata.idempotency_key`: `mill-board:original:<original_id>`, sent as remind-me's unique key, and
  `metadata.payload_hash`: a hash of the canonical payload (content, project, original `source`,
  `answers`), excluding `capture`, so cross-source captures of one answer are identical replays.
  **Cross-source replay prerequisites:** a board confirmation names the original answer **explicitly**
  (`original_id` it was shown from); it is never matched to an earlier capture by guessing from
  content. The original source and exact target answer (the `answers` question) must match the
  existing row before replay; if they cannot be established, the capture stays pending, not a 409
  and not a new row. Original-source verification also checks for a later correction, hold or
  superseding answer on the same scope (D1161) and refuses to capture a superseded one.

The board then appends the returned `D<number>` to the card's `log_refs` through the existing
`card_update` path, so it shows in `card_get` with its live status. It does not copy the text back.

## Failure handling: retry, no double write

1. **Write-ahead intent, then eligibility only after confirmed acceptance.** Inbox actions are applied
   outside the board (`Escalations::act` in `board.rs::inbox_act`, BBP on the orch host), so a local
   commit after the call leaves a crash window with no capture, and a commit before it could log a
   refused action. So: before sending, the board persists a capture entry `{key, content, rationale,
   state: intent}` whose key carries a stable action identity (the escalation id and fenced revision
   plus the action). That identity is **sent to BBP** with the action as an exact action and payload
   receipt, and reconciliation matches on it, never on "the escalation is now resolved": if two
   actions race on one revision, an accepted escalation does not show which intent won, so only the
   intent whose receipt BBP returns is promoted; the loser is discarded. Today `Board::inbox_act` sends
   ordinary actions with `decision: None` and `Escalations::applied` correlates only single-command
   actions carrying a decision id. So a prerequisite slice extends this to carry the identity on every
   action and defines recovery for multi-command actions (all commands matched, or the intent stays
   `intent`). Until it lands, inbox capture is not enabled; the decision comment path is unaffected. It becomes `queued` (eligible for delivery) only once the external outcome is
   confirmed accepted. After a crash or lost response the entry stays `intent` and reconciliation
   reads the escalation's outcome from BBP: accepted moves it to `queued`, refused or superseded
   discards it with a note, unreadable keeps it `intent` and visible. A decision comment on a card is
   local, so it commits the entry as `queued` in the same write. Entries live in card data (no SQLite
   schema change, ADR-0007). A remind-me outage never blocks him; delivery is separate from the action.
2. A background pass (same loop shape as the 60 s log refresh) sends queued entries, oldest first,
   with the key, a 2 s timeout and backoff (1 min, doubling, cap 1 h).
3. **No double write needs an authoritative unique key at remind-me.** Lookup-before-POST alone does
   not give idempotence: two workers can both see "absent", and a just-written row may not yet be
   visible. So this design **requires** remind-me to enforce `metadata.idempotency_key` as unique and
   return the existing row (and its number) on a repeat. That is a prerequisite: slice 2 does not start
   until remind-me has it. The key binds to an immutable canonical payload: a repeat with the **same**
   payload replays the original row and number; a repeat with a **different** payload (content,
   project, provenance or `answers`) is rejected visibly (`409`), never answered with the existing
   number, so the caller cannot log a capture against a D-number whose contents differ. Because the key
   is the original answer's identity, two agents pointing at the same message, or an external capture
   followed by his board confirmation, attach to the **one** existing decision instead of allocating
   another. Tests: identical retries, overlapping sends, conflicting payloads on one key, two source
   paths for one original answer concurrently. Exactly-once is claimed only from that contract, never from read-before-write.
   If remind-me cannot offer it, the fallback is a durable single-writer reservation: one board
   process holds a persisted lease and a per-key `sending` mark written before each POST; after a crash
   or lost answer the entry is `unknown`, and reconciliation (lookup by key, and by `source`) either
   adopts the row or, if it cannot tell, stays `unknown` and shows on the card for a person. It never
   re-posts an `unknown` entry blindly. Tests: two concurrent workers, lost response, POST succeeded
   but lookup lags, restart mid-send.
4. A `4xx` other than 429 (unregistered project, bad shape) is not retried: the entry becomes
   `refused` with remind-me's reason, shown on the card, and a `blocker` comment is added once.
5. A queued entry older than 7 days shows on `board_stale`. Entries are kept until logged or refused.

## The REST call and token

- Reuses `--remind-me-url` and its https-or-loopback rule from `logref.rs`.
- A second token, `--remind-me-write-token-env`, separate from the read token. It is read from the
  environment, never logged, never sent over plain http to a non-loopback host. Without it the board
  refuses to queue captures and says so (the approval still works).
- The token must be **receiver-enforced** to create decision rows only, and only in the configured
  projects. This is a prerequisite for enabling delivery, not a preference: a separate environment
  variable does not limit authority. If remind-me cannot issue such a token, capture stays visibly
  unavailable ("capture disabled: no constrained credential") and no broader token is accepted as a
  fallback. A test starts the board with an unrestricted token and expects delivery refused.
- `RemindMeLog` stays read-only. A small `DecisionSink` port (`fn write(&Capture) -> Result<LogRef>`)
  has the REST adapter and an in-memory fake, so the domain stays free of I/O. No abstraction before
  two call sites: the inbox and the decision comment are the two.

## Slices (each its own PR, after approval)

1. `Capture` type, queue on the card, actor test for `stated`, pending entry for agent approvals.
2. `DecisionSink` port, REST adapter, token flag, keyed retry (failure handling, step 3), fake; tests for outage, lost
   answer, duplicate delivery, `4xx`, wrong actor.
3. Wire inbox actions and the decision comment; append the number to `log_refs`.
4. Card view line: queued, logged D-number, refused with reason.

## Questions for Nano

1. **Which actions write a row?** Recommend the list above (words-bearing choices only).
2. **Project mapping.** remind-me refuses unregistered projects. Recommend a small map in board
   settings (board project to remind-me project), refusing capture for a project with no entry.
3. **Idempotency.** Will remind-me enforce a unique `metadata.idempotency_key`? Recommend yes, as a
   prerequisite; otherwise the single-writer reservation fallback above.
4. **Agent approvals.** Recommend pending until verified against the original answer (above) over
   writing a `default` row.

## Out of scope

Flagging answered questions and superseded decisions on cards (the reconciler, #1766), the inbox read
grant (#1872), migrating old `decision` comments.
