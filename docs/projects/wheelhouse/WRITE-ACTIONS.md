# Wheelhouse: write actions from the tabs (design note, card #1798)

Design only. No code starts until Nano approves this note. Facts below were read from the
repo on 2026-12-14: `rusty_mill_board` `api.rs` and `duties.rs`, `rusty_term` `child_env.rs`,
and `wheelhouse` `board/` and `lel/`. Builds on the read-only Mill Board tab (S1-S5, #1706)
and parent #1706's rule that Wheelhouse owns no data (README).

## The rule

A tab write is one call to one board operation, made as Nano, through the client the reads
already use. The board decides whether it is allowed. The tab holds no gate rule, no
capability rule and no copy of the workflow, and it never shows a write as done until the
board has said so. Nano's decision D1056 (the tab adds no "needs Nano" rule) is this rule
for reads; here it extends to writes.

## Writes offered

Each row is one closed `Write` variant, as `Read` is for reads (`board/mod.rs`). A variant
maps to exactly one op name. Nothing else can be sent.

| Tab | Action | Board op | Arguments the tab sets | Gate behaviour (the board's, unchanged) |
| --- | --- | --- | --- | --- |
| Mill Board | Move | `card_move` | `id`, `to`, optional `state` | The board checks capability, project scope, claim, gates and card state. A gate move needs `admin`. The tab shows the board's refusal text. |
| Mill Board | Comment | `card_comment` | `id`, `text`, `kind` (note, question, decision, blocker), optional `resolves` | Plain write; the board caps text at 2 KiB. |
| Mill Board | Approve a gate | `card_approve` | `id`, `to`, `digest`, `verbatim`, `source`, `pr_head` when the board's card names one | Digest fence, `verbatim` and `source` required, separation of duties, merge and unblock filed pending until the owner confirms: all the board's. |
| Let Em Loose | Approve, Reject, Choose | `inbox_act` | already built (`lel/act.rs`): `rev` fence, `dry_run` first | Unchanged. It becomes the first user of the shared write path, nothing more. |

Not offered in v1, each by choice and not by omission:

- `card_close`, `card_unclose`, `card_archive*`, `card_update`, `card_add`. Closing is
  irreversible in effect (Done is final) and AGENTS.md wants a person's separate instruction;
  a close key is its own later slice with a required reason (Q1013).
- `card_claim`, `card_release`, `card_take`, `card_review`, `card_plan`: agent working verbs.
  Nano steers; agents take cards.
- `approval_issue` (BBP receipts) and `inbox_act` `refine`: a receipt needs a token
  credential of its own and its own readback; deferred, not designed here.
- Anything under `settings_*`, and any bulk action. `card_approve` says "never for a bulk
  ask", so the tab has no multi-select write at all.
- Portfolio Intelligence has no writes (D1060). The terminal tab is not a board write.

## How the tab authenticates as Nano

Same path as every read, nothing new:

1. The tab returns an opaque `Call::Write(Write)`. The host runs it on a worker thread:
   `rusty_mill_board --call OP --call-args JSON --board-url URL`. The tab does no I/O.
2. The child inherits `MILL_BOARD_CLIENT_TOKEN` from the Wheelhouse process. The GUI never
   holds the token or an HTTP client (Nano, 2026-11-30). The client refuses plain HTTP off
   loopback and does not follow a redirect with the token (`client.rs`).
3. Panes cannot borrow it: `child_env.rs` removes the variable from every pane child, so an
   agent running in a terminal block never sees Nano's token.
4. The credential is Nano's own admin token, the one `inbox_act` already needs. It is the
   only kind `card_approve` accepts for the owner: the board refuses an admin approval from
   a connector or a named role (`api.rs`, "signed-in credential of your own"). The board
   attributes every write to that token's actor, so history shows Nano, not Wheelhouse.
5. On open the tab calls `board_whoami` once (a read). If the credential lacks a capability,
   the matching write key is hidden and the tab says "read-only" in plain text. This is a
   display aid only; the board still refuses what the credential cannot do.

One token for reads and writes in v1. A second, narrower write token would still need
`admin` to approve and to cross gates, so it narrows nothing that matters (Q1011).

## Proof that each write is the board's own operation

The acceptance asks for proof, so each guarantee has a test in the first slice.

| Guarantee | How it holds | Test |
| --- | --- | --- |
| G1 Same op. A write is one op call; no composed or fallback calls. | `Write::op()` returns one name per variant. A refused `card_approve` never falls back to `card_move`; the tab never retries a refusal. | Unit: every variant's op name, and that the client argv is exactly `--call OP --call-args JSON`. |
| G2 Same arguments. | The tab builds the board's own argument names, nothing extra. | Drift test in `rusty_mill_board/tests/` (like `lel_fixture_drift.rs`): each variant's args validate against the schema of `rusty_mill_board::api::ops()`, the op exists, no unknown or missing required field. A board rename fails CI. |
| G3 Same gates. | The tab computes none. `board_columns` `gate` flags only pick which verb the tab shows; they never decide an outcome. | Parser tests on golden board refusals (gate without admin, stale digest, merge without `pr_head`, approver authored the card, claim missing): the tab shows each text unchanged. A grep test that no op-name string appears in `board/` outside the `Read` and `Write` tables. |
| G4 Fence on what Nano saw. | Approve passes the `text_digest` of the `card_get` read taken when the readback was drawn. Two board answers mean the readback is stale, and the tab handles both the same way: a refusal "title or body changed since it was read back" (the ordinary case, an error from `duties::approve_in`), and a successful reply with `outcome: expired` (pending filings made on other text). Either one voids the confirmation; the tab re-reads, draws a fresh readback and never resends. Move has no such fence today; see "Move needs a board fence". | Unit: each of the two answers voids the confirmation and leads to a re-read, never a second write. |
| G5 No guessing after a timeout. | A write that times out (40 s) or loses its pipe has an unknown outcome. The tab says so, re-reads the card, and never resends on its own. | Unit: timeout leads to "outcome unknown" and one `card_get`, no second write. |
| G6 No back door. | `board/` gets no store handle and no HTTP client; writes exist only as `Write`. | Compile-time (closed enum, no other sender) plus the grep test above. |

## Approve in detail

`card_approve` is written for a conversation: read the card back, ask "Approve?", pass the
owner's answer as `verbatim`. The tab does the same, on screen:

1. Nano selects a card sitting at a gate (the tab offers Approve only where `board_columns`
   shows a `gate: true` transition from the card's column, or the card carries `gate:owner`).
2. The tab runs `card_get`, draws the readback (number, title, gate `from` to `to`; for a
   merge the PR and head the card shows) and keeps that read's `text_digest`.
3. Nano presses the Approve button. No default key and no Enter-to-approve; the confirm
   (D58) names the card number, so a stray key cannot approve.
4. The tab sends `card_approve` with `digest`, `verbatim` = the readback text exactly as
   drawn plus the line `Approve pressed in the Wheelhouse confirm` (what happened, not who: the board authenticates only the credential), and `source` =
   `wheelhouse:board:card-<n>:<digest>` (audit data; the board does not verify it).
5. The reply's `outcome` is shown in the board's words: `moved`, `recorded` (merge or
   unblock filed or confirmed) or `expired` (read it back again).

The tab also sends the readback's card `rev` as `if_rev` (owner approved 2026-12-15): the digest does not cover
the column, so only the rev binds the approval to the gate shown. A stale rev is refused with nothing written.

A merge approval needs `pr_head`. The readback names the pull request (`Pull request: owner/repo#N`)
and the head, both from the same fresh `card_get`: the PR from the response's top-level `refs` (a typed
`pr:owner/repo#N`, or a GitHub pull `url:` ref, which reads as the same PR) and the head only from the
pending filing (`duties[].pr_head`): the board's refs carry no head, so a `@head` on a ref is never trusted.
A merge confirm needs exactly one canonical PR and one full head (40 or 64 lowercase hex); none, several,
malformed, abbreviated or conflicting ones withhold Approve. With no pending filing there is no head, so
the tab offers no merge approval and the board's own refusal ("a merge approval needs pr_head") stands. It
never guesses a head. Whether a screen press counts as the explicit approval AGENTS.md and
the op description require is Nano's call (Q1012).

## Move needs a board fence

Raised in review of this note. A client-side re-read cannot close the race between Nano's
confirm and the board applying the move; only an atomic check inside the board can. So Move
is not offered until the board has one. Proposal (Q1014): `card_move` gains an optional
`if_rev` (the card `rev` Nano saw) and the board refuses the move, with its reason, when the
stored `rev` differs. That is a Mill Board API change: its own card and approval, not part of
this note. W3 waits for it. Comment and Approve do not need it (a comment is additive;
Approve carries the digest fence). The `Move` variant and its drift test then include
`if_rev`, and the tab always sends it.

## Move and Comment in detail

- **Move.** Select a card, pick a column from `board_columns`, one confirm line ("Move #1798
  to Building?"). The board runs its normal checks. Today `card_move` takes only `id`, `to`
  and `state`, and acts on the latest stored card, so a card another actor changed after the
  confirm can still be moved (see "Move needs a board fence"). Moves that cross a gate by an admin are
  recorded by the board as a plain admin move; the tab does not turn them into approvals.
  Nano uses Approve for a gate he wants on the ledger with a readback.
- **Comment.** A compose box in the card detail pane (S5). Enter sends, Esc discards. No
  confirm: the box is the intent. `resolves` is offered only for the card's open questions
  and blockers, which `card_get` already lists.

Keys and visual frames are decided in the build slices; frames wait for the design expert on
Nano's machine, as for S2 (D1057). Every write control is text plus colour, never colour
alone (gui-design D7, D26).

## For the other writers (#1799, #1802)

The contract any Wheelhouse writer follows, so #1799 and #1802 can cite it and not restate
it: a closed variant per owning-system op; the owning system's own interface and gates; the
credential held outside the GUI and out of every pane; the owner's refusal shown verbatim;
no retry of a write; re-read after every write.

- **#1799 (markdown editor).** Its writes go to the DocStore through the store's own port.
  It inherits G1 to G6 in spirit, with its own op set; it needs no board op.
- **#1802 (browser build).** A WASM page cannot spawn the client, so it needs its own auth
  design: the board's session path and a token that page script cannot read. That is
  #1802's note. This note sets one constraint: a browser write is the same `Write` variant
  to the same op, never a second implementation of the rules.

## Slices

Each slice is one PR, after Nano approves this note. All are in project `wheelhouse`.

| Slice | Content |
| --- | --- |
| W1 | `Write` enum, `Call::Write` path through the shared client, reply and outcome parsing, `board_whoami` read-only mode, the drift and refusal tests. Pure; no UI. |
| W2 | Comment from the card detail pane. |
| W3 | Move, with its confirm. Waits for the board's `if_rev` fence (Q1014). |
| W4 | Approve, with readback and digest. |
| W5 | LEL's `inbox_act` moves onto the W1 path (no behaviour change). |

Later, each with its own go-ahead: close (Q1013), BBP approval receipts, `refine`.

## Open questions

Logged in remind-me (project Wheelhouse), cited by number. Recommendations
are marked.

- **Q1011.** One admin token for reads and writes, or a separate write token? Recommend one
  (above).
- **Q1012.** Does Nano's own press of Approve in the tab count as the owner's explicit
  approval for `card_approve`? Recommend yes: it is Nano acting directly, not an agent
  relaying, and the readback is on screen. If no, Approve stays in the board UI and W4 is
  dropped.
- **Q1014.** Add an optional `if_rev` fence to `card_move` in the board, and hold Move (W3)
  until it exists? Recommend yes (blocking for W3 only).
- **Q1013.** Close from the tab: in v1, or later? Recommend later, with a required reason.
