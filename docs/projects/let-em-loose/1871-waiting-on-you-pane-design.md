# "Waiting on you" pane beside the LEL inbox: design (card #1871)

Status: **draft for Nano's approval. No code until approved.** Nano, voice
2026-12-22, answered Q1050 with option b (card #1871 comment): re-commit the
design here (D94) and bring it for approval first. The earlier draft named on
the card (`/mnt/project-files/waiting-on-you/design-2026-12-17.md`) is not
readable, so this is rebuilt from the card's scope and the code on `main`.

## Problem

The LEL inbox only escalates decisions. Steps only Nano can do (a tap, a
machine, an approval) sit as tagged board cards and go stale. Nano asked
(voice, 2026-12-17) for one place to look.

## What it shows

One pane next to the LEL tab, three groups, each oldest first:

| Group | Source | Row action |
|---|---|---|
| Decisions | `inbox_list` (the same list the LEL tab shows) | none here; open the LEL tab to decide |
| Choose | `board_list` tag `needs-nano` | Dismiss |
| Do | `board_list` tag `needs-hands-on` | Dismiss |

Each row: where it is (card number and title, or inbox task), and the exact
step. For a card the step is its `state` line, else the first line of its
latest question or blocker comment. An empty group says so in words, so
silence never reads as "not loaded".

Q-MB3 (Mill Board tab) already counts `needs-nano` and `gate:owner` as "needs
Nano". This pane lists `needs-nano` only; `gate:owner` cards are workable
(Nano, 2026-12-22) and would flood Choose.

## Dismiss

Moves the card to Done with a "dismissed" comment; the tag strips on Done
(#1656). It uses the shared write path: dry run, then confirm (D173). A stale
`rev` re-reads and never retries. Dismiss is not offered on Decisions rows.

## Where it lives

- A pure controller beside `crates/apps/wheelhouse/src/lel/tab.rs`, same shape:
  no pixels, no I/O. A key returns the `Call` the shell must make through
  `rusty_mill_board --call`; the reply is fed back. At most one call in
  flight; a reply that does not match the phase is dropped.
- Read-only by default. No new store, no change to `inbox_act`, no token in
  the GUI.
- The session sweep that feeds Choose and Do is the companion card #1870 (in
  mill_board), not this one.
- Keys and visual frames wait for the design expert; the first slice is the
  controller and its tests, rendered as plain rows like the LEL tab.

## Acceptance (from the card)

The pane lists the same items as the three board queries; an empty group says
so; Dismiss goes dry run then confirm through the shared write path; existing
LEL tab tests pass unchanged.

## Slices

1. Controller and tests (pure). 2. Rows in the tab host, read-only. 3. Dismiss.
Each slice is its own PR; only the last says `Closes card #1871`.

## Open questions for Nano

1. Should Decisions rows be listed here at all, or only linked to the LEL tab?
   Recommend list them: one place to look is the whole point.
2. Should Dismiss exist on Do rows? A hands-on step is not done by dismissing
   it. Recommend Dismiss only on Choose, and let Do rows clear when the card's
   tag is removed. (This changes the card's scope; Nano decides.)
3. `inbox_list` needs an inbox credential; #1872 adds a read-only grant.
   Recommend building on #1872 rather than a full admin credential.
