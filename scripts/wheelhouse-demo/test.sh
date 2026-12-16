#!/usr/bin/env bash
# Offline check: demo.sh seeds a fresh board; a second seed against it is refused with no writes.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
log=$(mktemp); "$here/demo.sh" >"$log" 2>&1 &
pid=$!; trap 'kill $pid 2>/dev/null; rm -f "$log"' EXIT
for _ in $(seq 100); do grep -q 'Point Wheelhouse' "$log" && break; sleep 0.2; done
url=$(sed -n 's/.*MILL_BOARD_URL=\([^ ]*\).*/\1/p' "$log"); tok=$(sed -n 's/.*CLIENT_TOKEN=\([^ ]*\).*/\1/p' "$log")
count() { curl -fsS -H "Authorization: Bearer $tok" -H 'content-type: application/json' \
  -d '{"actor":"t","role":"human","project":"harbor"}' "$url/api/board_list" | grep -o '"number"' | wc -l; }
before=$(count); [ "$before" -eq 14 ] || { echo "expected 14 cards, got $before" >&2; exit 1; }
if "$here/seed.sh" "$url" "$tok" 2>/dev/null; then echo "second seed was not refused" >&2; exit 1; fi
[ "$(count)" -eq "$before" ] || { echo "refused seed still wrote" >&2; exit 1; }
if "$here/seed.sh" http://example.com:8787 x 2>/dev/null; then echo "non-loopback not refused" >&2; exit 1; fi
echo "ok"
