#!/usr/bin/env bash
# Start a disposable in-memory Mill Board for Wheelhouse demos and seed it. This is the only
# supported way to seed: there is no standalone seed command, so nothing here can write to a
# Board this script did not start.
#
# Identity: the board is launched here with an empty environment (no MILL_BOARD_DB, tick,
# GitHub or token settings), no --db, and a random token only this process knows. Seeding runs
# only after the launcher's own child is alive, its port was verified free beforehand, and the
# board answers to that random token, which no pre-existing board can.
# Usage: demo.sh      (BOARD_BIN overrides ./target/debug/rusty_mill_board)
# Test hook: DEMO_PORT=N picks the port (the launcher refuses if anything already listens).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin=${BOARD_BIN:-$here/../../target/debug/rusty_mill_board}
[ -x "$bin" ] || { echo "build it first: cargo build -p rusty_mill_board" >&2; exit 1; }
# Every request goes direct to loopback: no .curlrc, no inherited proxy settings.
curl() { command curl -q --noproxy '*' "$@"; }
token=demo-$RANDOM$RANDOM$RANDOM
port=${DEMO_PORT:-$(python3 -c 'import socket as s;k=s.socket();k.bind(("127.0.0.1",0));print(k.getsockname()[1])')}
URL=http://127.0.0.1:$port
TOKEN=$token
P=harbor

if curl -s -o /dev/null --max-time 1 "$URL/health"; then
  echo "refusing: something already listens on $URL" >&2; exit 2
fi
env -i PATH="$PATH" "$bin" --http "127.0.0.1:$port" --auth-token "$token" \
  --projects "$here/projects.json" >/dev/null 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
for _ in $(seq 50); do
  kill -0 "$pid" 2>/dev/null || { echo "board exited during startup; nothing seeded" >&2; exit 1; }
  curl -fsS "$URL/health" >/dev/null 2>&1 && break
  sleep 0.2
done
kill -0 "$pid" 2>/dev/null || { echo "board exited during startup; nothing seeded" >&2; exit 1; }
curl -fsS "$URL/health" >/dev/null || { echo "board never became healthy" >&2; exit 1; }

WHO='"actor":"demo-seed","role":"human"'
call() { # op json-body-without-braces
  local out
  out=$(curl -sS -H "Authorization: Bearer $TOKEN" -H 'content-type: application/json' \
    -d "{$WHO,$2}" "$URL/api/$1")
  case $out in *'"error"'*) echo "$1 failed: $out" >&2; exit 1 ;; esac
  printf '%s' "$out"
}
# Our random token must be accepted and the board must be empty: both hold only for the
# instance started above.
case $(call board_list "\"project\":\"$P\",\"limit\":1") in
  *'"cards":[]'*) ;;
  *) echo "refusing: board is not empty" >&2; exit 3 ;;
esac
q() { printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g'; }

n=0
declare -a nums
# add TITLE COLUMN TAGS-JSON [STATE]: creates a card and walks it to COLUMN.
add() {
  local title=$1 col=$2 tags=$3 state=${4:-} id
  n=$((n + 1))
  id=$(call card_add "\"project\":\"$P\",\"title\":\"$(q "$title")\",\"tags\":$tags" \
    | sed -n 's/.*"number":\([0-9]*\).*/\1/p' | head -1)
  [ -n "$id" ] || { echo "card_add returned no number" >&2; exit 1; }
  nums[$n]=$id
  case $col in
    backlog) ;;
    blocked|parked) call card_move "\"id\":\"$id\",\"to\":\"$col\"" >/dev/null ;;
    *)
      call card_move "\"id\":\"$id\",\"to\":\"ready\"" >/dev/null
      [ "$col" = ready ] && return
      call card_claim "\"id\":\"$id\"" >/dev/null
      for c in building qa review; do
        call card_move "\"id\":\"$id\",\"to\":\"$c\"" >/dev/null
        [ "$c" = "$col" ] && break
      done
      [ -n "$state" ] && call card_comment "\"id\":\"$id\",\"text\":\"$(q "$state")\",\"state\":\"$(q "$state")\"" >/dev/null
      ;;
  esac
}

add "Dock scheduler: batch arrivals by tide window" backlog '["feature"]'
add "Crane telemetry gaps after midnight rollover" backlog '["bug"]'
add "Berth map: show vessel draught limits" backlog '["feature"]'
add "Customs export: retry on 429" backlog '["bug"]'
add "Pilot roster import from CSV" ready '["feature"]'
add "Harbour fees: per-metre pricing tiers" ready '["feature","needs-nano"]'
add "Tug dispatch API: idempotency keys" ready '["feature"]'
add "Berth conflict detector" building '["feature"]' "Overlap check done, writing the fixtures"
add "Weather feed adapter" building '["feature"]' "Parsing gusts; wind chill next"
add "Container yard heatmap" qa '["feature"]' "QA on three screen sizes"
add "Fix duplicate vessel arrival events" review '["bug"]' "PR open, waiting for review"
add "Move fee tables out of code" review '["feature","gate:owner"]' "Needs your call on the fee schedule"
add "Port authority SSO" blocked '["feature"]' "Waiting on the authority's metadata file"
add "Legacy radio bridge" parked '["feature"]'

# Comments with variety, so card detail has a thread.
call card_comment "\"id\":\"${nums[6]}\",\"text\":\"Which tier boundary do we want: 100 m or 120 m?\",\"kind\":\"question\"" >/dev/null
call card_comment "\"id\":\"${nums[12]}\",\"text\":\"Option A keeps the current fees; option B moves to per-metre tiers.\",\"kind\":\"decision\"" >/dev/null
echo "Seeded $n cards in project $P"
echo "Point Wheelhouse at it: MILL_BOARD_URL=$URL MILL_BOARD_CLIENT_TOKEN=$TOKEN (project harbor)"
echo "Ctrl-C stops and discards the board."
wait "$pid"
