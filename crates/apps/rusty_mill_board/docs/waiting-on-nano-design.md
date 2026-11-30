# Waiting on Nano: tag rules for card #1656

Status: **approved by Nano, 2026-11-30**: "yes on all" to the four decisions below (thread message
`cmsg_017MoLbtrGAAcyE1PVPZXuN6GwPTnayGukcisC6zNtqYsc`). The `tag` filter and the strip-on-Done rule
are built; the migration is not applied yet. Tags are card data, so no
schema change (ADR-0007).

## Problem

Nano wants to ask an agent for his open items while driving. A decision can be answered by voice;
a deploy, a script run or a test on a real display needs a keyboard. Today the tags cannot tell
them apart and they go stale. Measured on the live board, 2026-11-30 (open and parked cards,
active projects; done cards excluded unless noted):

| Tag | Cards | Notes |
|---|---:|---|
| `needs-nano` | 26 | mixed: mediboard #365-#373, #1090, #1091, #1094 mix decisions and hands-on; #1573 and #1635 are stale |
| `needs:owner` | 9 | #265, #277, #431, #1238, #1320, #1321, #1397-#1399 |
| `needs-nano-go` | 0 | #1584 was already moved to `needs-hands-on` today |
| near-duplicates | 12+ | `needs-owner` (2), `owner-decision` (2), `waiting:nano` (3), `gate:owner` (5) |
| `needs-nano` on a Done card | 1 | #1653 (closed as duplicate) |
| wait only in the state line | unknown | no tag, so no query finds it |

`board_list` has no tag filter, and `inbox_list` fails with "no BBP host" (separate fix).

## Rules

1. **`needs-nano`**: the next step is a decision or an answer Nano can give by voice.
2. **`needs-hands-on`**: the next step is Nano's keyboard: deploy, run a script, test on a real
   display or machine.
3. **At most one of the two on a card**, for the next blocker. A card that needs a decision and then
   a deploy carries `needs-nano` until he decides, then the decider swaps it to `needs-hands-on`.
4. **A wait has a tag.** Writing "waiting on Nano" in a state line means setting one of the two. The
   state line says what he is asked, in one line; it is what the voice pass reads out.
5. **Whoever clears the wait clears the tag**, in the same `card_update` as the state change:
   the agent that ships the work, the one that records his answer, or Nano when he does the task.
6. **A card that closes loses both tags.** Enforced by the board (below), not by habit, because
   shipped cards are where the stale tags came from (#1569, #1570, #1586, #1653).
7. Retired: `needs-nano-go`, `needs:owner`, `needs-owner`, `owner-decision`, `waiting:nano`.
   `gate:owner` is a different thing (a protected move, see #1619); it stays and is not a wait tag.

## Migration (one time, after approval)

Each write passes the `rev` from the migration's own read of the card; a refused write (the card
changed since) is skipped and re-read, never forced, so a stale read cannot undo someone's edit.
A dry-run table first (card, old tags, new tag, one-line reason), which Nano can skim by voice, then
applied with `card_update` on the tag list only. Rules of thumb, from the card title and state line:

- Title starts "Decide", "Design", "Confirm", "ADR" or asks him to choose: `needs-nano`.
- Run, smoke-run, label, test, deploy, sync, "on a real display": `needs-hands-on`.
- State line says the decision is made or the work shipped (#1573, #1635, #1653): clear the tag.
- Unclear after reading the card: `needs-nano`, with a comment asking which. A wrong decision tag
  costs one spoken question; a wrong hands-on tag hides a decision.

Provisional split of the 26 `needs-nano` cards (to be read card by card in the dry run): about 15
decisions (#365, #371-#373, #757, #763-#765, #1094, #1196, #1199, #1650-#1652, #1655), about 8 hands-on
(#367-#370, #1090, #1091, #1176, #1434, #1630), and stale (#1573, #1635, #1653).

## How the voice pass asks

Add one argument to `board_list`: `tag` (exact match, also usable with `column` and `project`).
Small: the summary view already carries tags. The pass is then:

1. `board_list tag=needs-nano`, skipping any card whose column is `done` (recent Done cards still
   list; the board strips the tags on close and on later tag edits, but the query does not rely on
   it), read each card's title and state line aloud.
2. After the decisions, `board_list tag=needs-hands-on` and list the tasks without reading them out.

Parked cards are included: most of today's `needs-nano` cards are parked, and a parked card waiting
on him is exactly what a drive is for. The web UI already shows tags; a saved filter is not needed.

## Decisions for Nano

1. **Two tags, rules 1-7 as written?** Recommended: yes.
2. **Board strips both tags when a card moves to Done** (rule 6), rather than relying on habit?
   Recommended: yes; it is a few lines in the close path and removes the main source of stale tags.
3. **Fold the machine-specific tags too** (`needs:live-run`, `needs:game-machine`,
   `needs-nano-desktop`, `needs-root-host`, 12 cards) into `needs-hands-on`, with the machine named in
   the state line? Recommended: yes in the same migration, so "your keyboard" is one list. These are
   outside the card's stated three tags, so say no if you want them left alone.
4. **Parked cards included in the voice pass**, as above? Recommended: yes.

## Build, after approval

1. `tag` filter on `board_list`, with tests (match, no match, combined with `column`).
2. Strip the two tags on close (board rule), with a test.
3. Migration: dry-run table to Nano, then apply, then record the rules in the board's agent
   instructions and in remind-me.

Out of scope: the BBP decision inbox host, and any change to columns.
