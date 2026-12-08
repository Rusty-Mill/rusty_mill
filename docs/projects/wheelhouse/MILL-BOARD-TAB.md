# Wheelhouse: Mill Board tab (design note, card #1706)

Design only. No code starts until Nano approves this note. Facts below were read from the
repo on 2026-12-07 (`rusty_mill_board` `api.rs`, `client.rs`; `rusty_term` `gui/lel_*.rs`).

## What it is

A tab in Wheelhouse that shows Mill Board: cards by column, what needs Nano, and progress
per project. Read-only first. Mill Board stays the authority for cards, milestones and
progress. Wheelhouse owns no data (README), so the tab keeps a view of the last replies and
nothing else.

Out of scope: moving, editing, claiming or commenting on cards; any Mill Board API change;
replacing the Mill Board web UI; animation of flow (see Overlap).

## Data it reads

Every read goes through the board client the Let Em Loose tab already uses:
`rusty_mill_board --call OP --call-args JSON --board-url URL`, run as a child process. The
child inherits `MILL_BOARD_CLIENT_TOKEN`; the GUI never holds the token or an HTTP client
(Nano, 2026-11-30, `lel_feed.rs`). The tab never opens the board's store.

| Panel | Board op | Used for |
| --- | --- | --- |
| Project picker | `board_projects` | Projects the credential may see. |
| Column order | `board_columns` | Column ids, order and kinds. The tab hard-codes none. |
| Columns | `board_list` (summaries, `project`, `column`, `limit`/`cursor`) | Cards per column. Done cards follow the board's own `done_days` shelf. |
| Needs Nano | `board_list` with `tag` `needs-nano`, and `gate:owner` | The board's own tags; the tab computes no "needs Nano" rule of its own. |
| Progress | `board_milestones`, `board_metrics` | Per milestone `progress {total, done, blocked, ready_to_close}`; open and shipped counts per project; idle list. |
| Roadmap lanes | `board_roadmap` | Now, next, later, blocked, shipped. Later slice. |
| Card detail | `card_get` with `history: recent` | A side pane for the selected card. |
| Change check | `board_events` (`tail`, `after`) | Cheap "did anything change" test (Refresh). |

Only these read ops are representable. The tab's call type is a closed enum of them, as
LEL's `Call` is, so a write cannot be asked for by mistake. The board's own role and project
scope still decide what a credential sees; the tab shows what it is given.

`inbox_list` is not read here. The decision inbox and its chip are the Let Em Loose tab's.
The Mill Board tab may link to it and never duplicates it.

## How it refreshes

Today the LEL tab reads on open and on a Refresh key; it has no timer. The Mill Board tab
needs a little more, because a board changes while it is open.

1. On open: `board_projects`, `board_columns`, then `board_list` and the progress panels for
   the chosen project. A Refresh key repeats them.
2. While the tab is visible: every 20 s, one `board_events` call with `after` set to the
   last cursor. No events: do nothing. Events or `resync: true`: re-run `board_list` and the
   progress ops. The events call is the board's own "poll the change log" interface.
3. While hidden or closed: no calls.
4. One call in flight, as in LEL. A reply that no longer matches the phase is dropped. A
   failed call keeps the last good data on screen and shows one line of text with the
   board's own reason; the next tick retries.

The poll interval and the cursor are the tab's state, not the board's.

## Seam it needs from #1705

The tab-seam decision (DECISIONS.md) says `rusty_term::gui` gets a small tab trait (draw,
input, optional badge chip), added when #1705 has LEL as its first caller. LEL does not need
all that the Mill Board tab does. The additions below are what this note asks #1705 to leave
room for. None is built before a real caller needs it.

| Need | Why LEL does not show it | Proposal |
| --- | --- | --- |
| Timer tick while visible | LEL has no timer | The host calls `tick(now)` on the visible tab only. Default no-op. |
| Visible and hidden events | LEL closes and reopens | `shown()` and `hidden()` on the trait, so polling stops when hidden. |
| Board calls as data | LEL's tab returns `Call` and the window runs it | Keep that shape: the tab returns an opaque request, the host runs it and returns the reply. The tab does no I/O. |
| One shared board client | `lel_feed::Board` lives with LEL | Move it to a Wheelhouse module both tabs use. Two real callers justify it. It spawns the client, applies the 40 s limit, caps the reply at 4 MiB, and never sees the token. |
| Config | `[lel] board_url`, `board_client` | One `[board]` section with `url` and `client`; `[lel]` stays a fallback (config-fallback decision). See Q-MB2. |
| Badge chip | LEL has one for the inbox count | Optional, and the Mill Board tab starts without one. |

If #1705 ships with only LEL's needs, the tick and visibility hooks are a small follow-up
on the trait, added by the first Mill Board slice that needs them.

## View model and tests

Pure code, no pixels and no I/O, as `lel_tab.rs` is: replies in, view model out, request
out. Tests per slice: happy path, empty board, empty project, board error on each panel
(last good data kept), paged `board_list` (`next_cursor`), `resync`, stale reply dropped,
credential that sees only some projects.

## Design and layout

Reviewed against the GUI design pack (`docs/projects/term/gui-design/DECISIONS.md`):

- A dedicated tab, as LEL is (D53), with the tab pattern of D10. No split-tree block.
- Pixel-drawn chrome, not the terminal's cell grid (Nano, voice, 2026-12-07, card #1706: "pixel-based for
  the app tabs, with the terminal staying on cells"; this replaces the D38 cell-grid default). Fixed
  surface and text tokens, accent from the terminal theme (D34). Status is never colour alone (D7, D26): a glyph and a word with every colour.
- Layout: a column strip (one column per board column, count in the header) with the card
  list under the selected column; cards show number, title, project, claim and tags. A
  Needs Nano list sits first. A progress strip shows each milestone as `done/total` text and
  a bar. The columns view is a list per column, not a draggable kanban.
- Keys: arrows to move, Enter for detail, Esc to close detail, a Refresh key, and a project
  picker. States follow D26. No key writes.
- Visual frames for this tab are a later step. The Paper design server runs locally on
  Nano's machine (CLAUDE.md), so a cloud session cannot draw them. See Q-MB4.

## Overlap

- **#20, live flow view.** Closed as won't-do (card shows `closed: wont_do`, 2026-12-07).
  This tab does not animate or replay events. It uses `board_events` only to decide when to
  re-read.
- **#789, milestone growth.** A web UI change (PR #2156, in validation) that sizes a roadmap
  mark by `progress.total`. This tab reads the same `board_milestones` data and shows it as
  text and a bar. It shares no code and copies no scale rule.
- **Let Em Loose tab.** Owns the inbox and claims. This tab only links to it.

## Slices

Each slice is one PR. All wait for Nano's approval of this note, and S2 onward for #1705.

| Slice | Content |
| --- | --- |
| S1 | Read-op enum, shared board client reuse, view model and tests. Pure; can start before the seam exists. |
| S2 | Rendered read-only Columns for one project, project picker, manual Refresh. Needs the #1705 seam. |
| S3 | Needs Nano list and Progress strip. |
| S4 | Visible-only polling by `board_events`. Needs the tick and visibility hooks. |
| S5 | Card detail pane (`card_get`). |

Writes (move, comment, claim) are a separate card with its own go-ahead.

## Open questions

Recommended defaults are in [QUESTIONS.md](QUESTIONS.md) (Q-MB1 to Q-MB4).
