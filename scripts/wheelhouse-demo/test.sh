#!/usr/bin/env bash
# Offline checks, all on loopback with disposable boards:
#  1. demo.sh seeds 14 cards.
#  2. Negative fixture: a pre-existing EMPTY board with project harbor sits on a port; demo.sh
#     pointed at that port refuses and the board sees zero mutations (no events, no cards).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin=${BOARD_BIN:-$here/../../target/debug/rusty_mill_board}
pids=(); log=$(mktemp)
trap 'kill "${pids[@]}" 2>/dev/null || true; rm -f "$log"' EXIT
port() { python3 -c 'import socket as s;k=s.socket();k.bind(("127.0.0.1",0));print(k.getsockname()[1])'; }
curl() { command curl -q --noproxy '*' "$@"; }
api() { curl -fsS -H "Authorization: Bearer $2" -H 'content-type: application/json' \
  -d "{\"actor\":\"t\",\"role\":\"human\",$4}" "http://127.0.0.1:$1/api/$3"; }

# 1. happy path
# A dead inherited proxy must not capture any request: the seed still reaches the owned board.
export http_proxy=http://127.0.0.1:9 HTTP_PROXY=http://127.0.0.1:9 ALL_PROXY=http://127.0.0.1:9
"$here/demo.sh" >"$log" 2>&1 & pids+=($!)
for _ in $(seq 100); do grep -q 'Point Wheelhouse' "$log" && break; sleep 0.2; done
url=$(sed -n 's/.*MILL_BOARD_URL=\([^ ]*\).*/\1/p' "$log"); tok=$(sed -n 's/.*CLIENT_TOKEN=\([^ ]*\) .*/\1/p' "$log")
p=${url##*:}
n=$(api "$p" "$tok" board_list '"project":"harbor"' | grep -o '"number"' | wc -l)
[ "$n" -eq 14 ] || { echo "expected 14 cards, got $n" >&2; exit 1; }

# 2. existing empty local board: refused, zero mutations
ep=$(port)
env -i PATH="$PATH" "$bin" --http "127.0.0.1:$ep" --auth-token other \
  --projects "$here/projects.json" >/dev/null 2>&1 & pids+=($!)
for _ in $(seq 50); do curl -fsS "http://127.0.0.1:$ep/health" >/dev/null 2>&1 && break; sleep 0.2; done
events() { api "$ep" other board_events '"limit":100'; }
before=$(events)
if DEMO_PORT=$ep "$here/demo.sh" >/dev/null 2>&1; then echo "existing board was not refused" >&2; exit 1; fi
[ "$(events)" = "$before" ] || { echo "refused run still wrote events" >&2; exit 1; }
[ "$(api "$ep" other board_list '"project":"harbor"' | grep -c '"number"')" -eq 0 ] \
  || { echo "refused run created cards" >&2; exit 1; }
echo ok
