# Cards point at the global decision and question log: design for card #1711

Status: **approved by Nano, 2026-12-07** (decision card in the Mill_Board thread: "Approve, REST read endpoint"). Built in the same PR. Deviations from the draft: `log_refs` is set through `card_update` only (not `card_add`); the badge is filled by a 60 s background refresh (`--log-refresh-secs`); the adapter's REST query (`GET /api/memories?tags=<ref>`, matched on `metadata.decision_ref` / `question_ref`) is built from remind-me's stored shape and still to be confirmed against a live instance.
Source: Nano, voice 2026-12-07 (remind-me `mem_90174b4fd04b4c88af136e4288da8987`); log rules are
rusty-remind-me D205, D208 (`mem_1346fcb2743d47dba52454e3e445d257`, `mem_99749fe816d0413f814b657f5d83ba74`).

## Problem

A decision or question tied to a card is copied into a `decision` or `question` comment. The copy
drifts: remind-me supersedes or answers it and the card still shows the old text. remind-me is the
one authoritative log (D1001+ and Q1001+, legacy numbers kept with their project). The card should
hold the number and nothing else.

## Overlap check

- **`decision` / `question` comment kinds** (`domain.rs`): free text, stored on the board, a question
  stays open until a later comment `resolves` it. They are the copy this card removes. Kept as is for
  history and for notes with no log entry; the agent rule (card #1713) says to log first, then cite.
  Nothing migrates (out of scope).
- **`external_refs`** (`external.rs`, ADR-0006): observation-only pointers to execution (Codex thread,
  PR, Actions run), capped at 8, with an observed state the board never reads to decide anything.
  Same pointer idea, wrong shape: a log ref has no provider and its state is looked up, not
  recorded. A separate field keeps both simple. No reuse of `Provider` or `RefState`.
- **`card_comment resolves`**: unchanged. The log owns "answered"; a board comment does not.

## Design

**Stored** (card data, no SQLite schema change, ADR-0007): `log_refs: Vec<LogRef>`, at most 8.

```rust
pub struct LogRef { kind: LogKind /* Decision | Question */, number: u32, project: Option<String> }
```

Parsed from `D1004`, `Q1007`, or `rusty_term D44` (project required below 1001, refused at or
above 1001, so one number never means two things). The canonical string is the only thing
persisted; `number >= 1001` is global. No title, text, status or answer is stored.

**Written** by `card_update` (field `log_refs`, add and remove through the usual rev check) and
`card_add`. A ref that does not parse is refused. A ref that parses but is not in the log is
**accepted** and shown as unknown at read time (the log may be ahead of or behind the board; refusing
would make a remind-me outage block card edits).

**Read** through a port, kept free of I/O details:

```rust
pub trait DecisionLog { fn lookup(&self, r: &LogRef) -> Result<LogEntry, LogError>; }
pub enum LogEntry { Decision { text, live: bool, superseded_by: Option<LogRef>, url }, Question { text, answered_by: Option<LogRef>, blocking: bool, url } }
pub enum Resolved { Found(LogEntry), Unknown, Unreachable(reason) }
```

Adapter: `RemindMeLog`, blocking HTTP through `crate::http` like `github.rs`, config
`--remind-me-url` and a token env var, with a short per-ref cache (default 60 s) and a 2 s timeout.
A second adapter, an in-memory fake, is the test double. With no URL configured every ref resolves
`Unreachable("remind-me not configured")`.

**Statuses shown**: decision `live` or `superseded by D<n>`; question `open` or `answered by D<n>`,
plus `blocking`; and `unknown ref` or `unreachable` (never dropped, never guessed).

**Surfaces**
- `card_get` returns `log_refs` as `[{ref, resolved}]`, resolved at read time. Resolution failure
  fills `resolved`; it never fails the call.
- Card view: a "Log" block with text, status and a link per ref.
- Card face (board lists and `board_list`): a badge when a referenced question is open and blocking.
  Costs a lookup per card with refs, so it runs from the cache only (see question 2).

## Slices

1. **Field and parsing**: `LogRef`, validation, `card_update`/`card_add`, tool schema text, tests for
   parse, bound, duplicate. No network.
2. **Port and adapter**: `DecisionLog`, `RemindMeLog`, cache, fake; tests: happy path, unknown ref,
   superseded decision, remind-me unavailable, timeout.
3. **Read-time resolution**: `card_get` and the card view.
4. **Face badge** for open blocking questions, tests for that path.

Each slice is its own PR to keep diffs small; slices 1 and 2 are independent.

## Questions for Nano

1. **How does the board reach remind-me?** Recommend its REST read endpoint with a read-only token
   (same host, ms-01 or remindme). MCP from the board would add a client dependency.
2. **Badge cost.** Recommend the face badge reads a cache that a background refresh (60 s) fills, so
   board lists never wait on remind-me. Alternative: resolve every ref on every list (slow, and a
   remind-me outage slows the board).
3. **Unknown refs.** Recommend accept and show "unknown", not refuse.
4. **Legacy `decision` and `question` comments.** Recommend keep them working, no deprecation yet;
   revisit after card #1713's rule has run for a while.

## Out of scope

Writing decisions or questions from the board, changing remind-me, migrating comment text, the
markdown exports and the agent rule (cards in remind-me and rusty_mill).
