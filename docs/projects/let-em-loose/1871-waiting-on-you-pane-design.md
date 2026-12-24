# "Waiting on you" pane beside the LEL inbox: design (card #1871)

Status: **approved as recommended**, D1229 (mem_d86857614dbe40378c3c21fc4451955f).
Nano tapped option A on decision card `cmsg_01Kb6QkF4682cDRBLBgAVcwZ672bYGKwN28gmbTCRFEzmw`
(2026-12-22T22:48:27Z, actor `user_017VLiNhKozoDrKfnzzxWqhg`), a harness
decision-chosen event. This settles what to build, not approval of code:
review, merge and owner gates still apply. **Verification limit:** the tap is
a harness event in the Claude project, not stored in this repository. D1229 in
remind-me records its card id, option, actor and time, but a reader without
remind-me or project access cannot re-check it from here; treat the approval
as the owner's recorded answer, not as something this document proves. If a
reviewer needs it re-confirmed, Nano can confirm in words. The route itself (re-commit the
design first) is Q1050, Nano's voice answer of 2026-12-22
(mem_3f5b3fa5e58b484abf875fe8e66b9d16). The earlier draft named on the card
(`/mnt/project-files/waiting-on-you/design-2026-12-17.md`) is not readable, so
this is rebuilt from the card's scope and the code on `main`.

## Problem

The LEL inbox only escalates decisions. Steps only Nano can do (a tap, a
machine, an approval) sit as tagged board cards and go stale. Nano asked
(voice, 2026-12-17) for one place to look.

## What it shows

One pane next to the LEL tab, three groups, each oldest first:

| Group | Source | Row action |
|---|---|---|
| Decisions | `inbox_list` (the same list the LEL tab shows) | none here; decide in the LEL tab |
| Choose | `board_list` tag `needs-nano` | Dismiss |
| Do | `board_list` tag `needs-hands-on` | none; clears when the tag is removed |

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
`rev` re-reads and never retries. Dismiss is offered on Choose rows only.

### A card with both tags

The wait-tag design (`waiting-on-nano-design.md`, rule 3) says at most one tag,
but the board's domain test `editing_a_done_card_cannot_bring_the_wait_tags_back`
accepts both on an open card. The producer invariant wins. A card tagged both
is shown once, in Do, with no Dismiss: the hands-on step is still required, and
Done would strip both tags and hide it. This is enforced twice: the pane drops
the Choose copy of a card that is also in Do, and the Dismiss write (slice 3)
re-reads the card at the fenced `rev` and refuses while `needs-hands-on` is
still on it. The UI affordance alone is not the guard.

### Empty is confirmed, not assumed

"Nothing waiting on you" is shown only after every query of the refresh came
back whole (no `next_cursor`, no refused card). Not yet loaded, failed or
partial is its own state with its own words; the host (slice 2) must never map
it to the empty note. Queries of one refresh may race a card's edit, so a card
whose `rev` differs between two queries refuses that refresh.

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

## Decisions taken (the three questions, as approved)

1. Decisions rows are listed in the pane (not only linked to the LEL tab).
2. Dismiss exists on Choose rows only. Do rows clear when the card's
   `needs-hands-on` tag is removed. This narrows the card's scope, which said
   Dismiss on every row.
3. Decisions are read through the read-only inbox grant from #1872, not a
   full admin credential. Slice 2 must confirm #1872 has landed; if it has
   not, that slice waits and asks.
