#!/usr/bin/env bash
# Start a disposable in-memory Mill Board on a free loopback port, seed it, and keep it up
# until Ctrl-C. The board gets an empty environment, so no inherited MILL_BOARD_DB, tick,
# GitHub or token setting can make it persistent or reach another service.
# Usage: demo.sh            (BOARD_BIN overrides ./target/debug/rusty_mill_board)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin=${BOARD_BIN:-$here/../../target/debug/rusty_mill_board}
[ -x "$bin" ] || { echo "build it first: cargo build -p rusty_mill_board" >&2; exit 1; }
token=demo-$RANDOM$RANDOM
port=$(python3 -c 'import socket as s;k=s.socket();k.bind(("127.0.0.1",0));print(k.getsockname()[1])')
url=http://127.0.0.1:$port

env -i PATH="$PATH" "$bin" --http "127.0.0.1:$port" --auth-token "$token" \
  --projects "$here/projects.json" >/dev/null 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT

for _ in $(seq 50); do
  kill -0 "$pid" 2>/dev/null || { echo "board exited during startup" >&2; exit 1; }
  curl -fsS "$url/health" >/dev/null 2>&1 && break
  sleep 0.2
done
curl -fsS "$url/health" >/dev/null || { echo "board never became healthy" >&2; exit 1; }

"$here/seed.sh" "$url" "$token"
echo "Point Wheelhouse at it: MILL_BOARD_URL=$url MILL_BOARD_CLIENT_TOKEN=$token (project harbor)"
echo "Ctrl-C stops and discards the board."
wait "$pid"
