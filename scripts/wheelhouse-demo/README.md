# Wheelhouse demo board

A throwaway, in-memory Mill Board with a believable project (`harbor`: 14 cards over every
column, a question and a decision comment) for screenshots and demos. Nothing persists.

```
cargo build -p rusty_mill_board
scripts/wheelhouse-demo/demo.sh      # prints the URL and token; Ctrl-C discards the board
scripts/wheelhouse-demo/test.sh      # checks seeding and that a second seed is refused
```

`demo.sh` owns the board process: it starts it on a free loopback port with an empty
environment (so no inherited `MILL_BOARD_DB`, tick or GitHub setting applies), waits for
`/health`, then seeds. `seed.sh` itself refuses non-loopback URLs and any board whose
`harbor` project already has cards, before writing anything.

Point Wheelhouse's Mill Board tab at it with the printed `MILL_BOARD_URL` and
`MILL_BOARD_CLIENT_TOKEN`, then pick the `harbor` project. The decision inbox needs BBP and is not seeded here.
