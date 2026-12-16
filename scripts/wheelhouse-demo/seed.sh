#!/usr/bin/env bash
# Seed a throwaway in-memory Mill Board with demo cards for Wheelhouse screenshots.
# Normally run by demo.sh, which owns the board process. Usage: seed.sh BOARD_URL TOKEN
# Refuses anything but a loopback URL, and any board where project harbor already has cards,
# before it writes a thing.
set -euo pipefail
URL=${1:?usage: seed.sh BOARD_URL TOKEN}
TOKEN=${2:?usage: seed.sh BOARD_URL TOKEN}
case $URL in
  http://127.0.0.1:*|http://localhost:*|http://\[::1\]:*) ;;
  *) echo "refusing non-loopback board $URL" >&2; exit 2 ;;
esac
WHO='"actor":"demo-seed","role":"human"'
P=harbor

call() { # op json-body-without-braces
  local out
  out=$(curl -sS -H "Authorization: Bearer $TOKEN" -H 'content-type: application/json' \
    -d "{$WHO,$2}" "$URL/api/$1")
  case $out in *'"error"'*) echo "$1 failed: $out" >&2; exit 1 ;; esac
  printf '%s' "$out"
}
existing=$(call board_list "\"project\":\"harbor\",\"limit\":1")
case $existing in
  *'"cards":[]'*) ;;
  *) echo "refusing: project harbor on $URL already has cards (not a fresh demo board)" >&2; exit 3 ;;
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
echo "Seeded $n cards in project $P at $URL"
