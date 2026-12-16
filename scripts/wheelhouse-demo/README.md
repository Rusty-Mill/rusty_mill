# Wheelhouse demo board

A throwaway, in-memory Mill Board with a believable project (`harbor`: 14 cards over every
column, a question and a decision comment) for screenshots and demos. Nothing persists.

```
cargo build -p rusty_mill_board
./target/debug/rusty_mill_board --http 127.0.0.1:8787 --auth-token demo \
  --projects scripts/wheelhouse-demo/projects.json &
scripts/wheelhouse-demo/seed.sh            # optional args: BOARD_URL TOKEN
```

Point Wheelhouse's Mill Board tab at it with `MILL_BOARD_URL=http://127.0.0.1:8787` and
`MILL_BOARD_CLIENT_TOKEN=demo`, then pick the `harbor` project. Run the seed once per board
start; it is not idempotent. The decision inbox needs BBP and is not seeded here.
