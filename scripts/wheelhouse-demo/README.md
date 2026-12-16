# Wheelhouse demo board

A throwaway, in-memory Mill Board with a believable project (`harbor`: 14 cards over every
column, a question and a decision comment) for screenshots and demos. Nothing persists.

```
cargo build -p rusty_mill_board
scripts/wheelhouse-demo/demo.sh      # prints the URL and token; Ctrl-C discards the board
scripts/wheelhouse-demo/test.sh      # checks seeding and the refusal of an existing board
```

`demo.sh` is the only way to seed: there is no standalone seed command. It starts the board
itself on a free loopback port with an empty environment (so no inherited `MILL_BOARD_DB`,
tick or GitHub setting applies, and no `--db`) and a random token only it knows, refuses if
anything already listens on that port, waits for `/health`, and seeds only after its own child
is alive and the board accepts that token and is empty. `test.sh` includes a negative fixture:
an existing empty local board is refused with zero mutations.

Point Wheelhouse's Mill Board tab at it with the printed `MILL_BOARD_URL` and
`MILL_BOARD_CLIENT_TOKEN`, then pick the `harbor` project. The decision inbox needs BBP and is not seeded here.
