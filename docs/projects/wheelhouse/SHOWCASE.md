# Wheelhouse: showcase walkthrough

How to show what Wheelhouse does today, on a disposable demo board, for a demo or screenshots.
It shows the GUI as it is; the glass look and the browser build are later, gated slices
([GLASS-LOOK.md](GLASS-LOOK.md), [RUST-UI-PILOT.md](RUST-UI-PILOT.md)). Write actions are
specified in [WRITE-ACTIONS.md](WRITE-ACTIONS.md) and the tab in [MILL-BOARD-TAB.md](MILL-BOARD-TAB.md);
this note repeats neither.

## Set up

1. `cargo build -p rusty_mill_board`, then `scripts/wheelhouse-demo/demo.sh`. It starts a
   throwaway in-memory board with a `harbor` project (14 cards across every column, a question
   and a decision comment) and prints a URL and token. Ctrl-C discards it. Details:
   `scripts/wheelhouse-demo/README.md`.
2. Start Wheelhouse with `MILL_BOARD_CLIENT_TOKEN` set to the printed token and its config
   `[board] url` set to the printed URL (the GUI never holds the token itself; the board
   client child inherits it).
3. Open the Mill Board tab and pick `harbor`.

The demo board is the only board to use here: the write steps below change cards.

## Walkthrough (about four minutes)

| Step | Show | What it proves |
| --- | --- | --- |
| 1 | Mill Board tab, all columns | One window reads the board's own columns; Wheelhouse hard-codes none |
| 2 | Open a card (#6 has a question, #12 a decision) | Card detail with history and typed comments |
| 3 | Move a card, confirm | Writes go through the board's own rules and refusals |
| 4 | Comment on a card | Additive write from the detail pane |
| 5 | Approve #12, the gated card | Readback, digest and `if_rev` fence, the board's words on the result |
| 6 | Terminal tab beside the board | The same window hosts the terminal |

## Outside the disposable dataset

This walkthrough is demo-only: it uses the synthetic `harbor` board and nothing else.

- **Let Em Loose inbox** and **Portfolio Intelligence** are outside the demo dataset. The demo
  does not seed them, and this note does not direct anyone to open an inbox or a configured
  Portfolio data source.
- **Glass look, browser build:** not built yet; they wait for the render pilot slices and
  Nano's gate.

## Status

Docs only. Move and Approve depend on write actions being enabled in the build you run; check
before a demo. The demo setup landed in [PR 2423](https://github.com/Rusty-Mill/rusty_mill/pull/2423):
`scripts/wheelhouse-demo/README.md`.
