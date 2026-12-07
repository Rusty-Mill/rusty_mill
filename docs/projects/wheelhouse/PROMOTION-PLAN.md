# Wheelhouse: promotion plan

Plan only. Nothing here is started by this PR. Cards #1704 to #1707 are owner-gated; each
needs Nano's go-ahead and its own PR. Facts below were checked against the repo on
2026-12-07.

## Today

- `rusty-mux-gui` is the bin of crate `rusty_mux_gui` at `crates/apps/rusty_mux/crates/gui`
  (layer `apps`). It links `rusty_term` with feature `gui` ("the one mux crate that links
  the rusty_term front end", pack D96) and the mux client, core, proto and status crates.
- The Let Em Loose tab is `gui/lel.rs` and `gui/lel_{act,feed,inbox,map,spend,tab,ui,view}.rs`
  inside `rusty_term` (about 3,300 lines), with `[lel]` keys (`board_url`, `board_client`)
  in `rusty_term`'s `config.rs`.
- The name `rusty-mux-gui` appears in `rusty_term` (`main.rs`, `config.rs`, `gui/{mod,source,
  window,keymap}.rs`), `rusty_mux` (`client/src/autostart.rs`, `server/src/main.rs`), the
  gui crate itself, and 14 docs/CI files.

## Order

| Step | Card | What | Gate |
| --- | --- | --- | --- |
| 1 | #1703 | This charter, decision log, questions and plan. Docs only. | Review |
| 2 | #1704 | Rename `rusty-mux-gui` to Wheelhouse. No behaviour change. | Owner |
| 3 | #1705 | Move the LEL tab code into Wheelhouse. | Owner |
| 4a | #1706 | Mill Board tab: design note, then code. | Owner |
| 4b | #1707 | Portfolio Intelligence tab: design note, then code. | Owner |

Steps 4a and 4b run in parallel after step 3. One change in flight per system.

## Step 2: rename (#1704)

Scope: crate, bin and directory names plus every reference listed above. No behaviour,
protocol or UI change. Names, cut-over and config compatibility are settled (DECISIONS.md names, no-alias,
config-fallback). Done when: workspace builds, the existing gui tests pass unchanged apart from names,
and the `rusty_term --gui` exec path (retired local mode, R1) launches the renamed binary.

## Step 3: move the LEL tab (#1705)

The tab code is a private part of `rusty_term::gui`. Moving it needs a seam so the library
stays the terminal only: `rusty_term::gui` exposes a tab/extension port, and Wheelhouse
supplies the LEL tab through it. The port's shape is settled (DECISIONS.md tab-seam). Constraints:

- The moved code keeps reading the live inbox feed and acting through the board client;
  it gains no new write path.
- The `[lel]` config keys move with it (config-fallback covers compatibility).
- Ask `rusty-term-expert` and `let-em-loose-expert` before shaping the port (Let Em Loose
  is under a design freeze until its first run, DECISIONS.md `lel-freeze` in Millwright;
  this is a code move, not a design change).
- Done when `rusty_term` has no `lel*` modules or `[lel]` keys, and the tab behaves the
  same in Wheelhouse.

## Steps 4a and 4b

Each starts with a design note under this directory, read-only first, for Nano's approval
before any code. #1707's note must settle its relation to portfolio-workbench-v2 so there
is no second drifting portfolio UI. Neither tab writes to its source system.

## Out of scope

A second shell, a new data store, writes into Mill Board / Let Em Loose / Portfolio
Intelligence, and extraction to its own repo.
