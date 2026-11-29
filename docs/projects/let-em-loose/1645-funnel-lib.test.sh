#!/bin/bash
# Tests for 1645-funnel-lib.sh. Offline: fixture JSON and in-memory fake hooks; no tailscale, sudo, board or network.
#   bash docs/projects/let-em-loose/1645-funnel-lib.test.sh
set -euo pipefail
unset CDPATH
# shellcheck source=1645-funnel-lib.sh
. "$(dirname "$0")/1645-funnel-lib.sh"

fails=0
ok() { if "$@" 2>/dev/null >/dev/null; then echo "ok   $*"; else echo "FAIL expected pass: $*"; fails=$((fails + 1)); fi; }
no() { if "$@" 2>/dev/null >/dev/null; then echo "FAIL expected refusal: $*"; fails=$((fails + 1)); else echo "ok   refused: $*"; fi; }
eq() { if [ "$1" = "$2" ]; then echo "ok   $3"; else echo "FAIL $3: got '$1', want '$2'"; fails=$((fails + 1)); fi; }

N=baileyai.tail4aeb63.ts.net
TS_OK='{"BackendState":"Running","Self":{"DNSName":"baileyai.tail4aeb63.ts.net."}}'

# ---- ts_name, issuer_action, listener_check
eq "$(ts_name <<<"$TS_OK")" "$N" "ts_name strips the dot"
tsn() { ts_name <<<"$1"; }
no tsn '{"Self":{"DNSName":"evil.example.com."}}'
no tsn '{}'
W=https://$N
eq "$(issuer_action "$W" <<<'MILL_BOARD_HTTP=127.0.0.1:8787')" append "absent issuer is appended"
eq "$(issuer_action "$W" <<<"MILL_BOARD_ISSUER=$W")" keep "same issuer is kept"
ia() { issuer_action "$W" <<<"$1"; }
no ia 'MILL_BOARD_ISSUER=https://board.baileyfam.us'
SS_OK='LISTEN 0 128 127.0.0.1:8787 0.0.0.0:*'
lc() { listener_check <<<"$1"; }
ok lc "$SS_OK"
ok lc $'LISTEN 0 128 127.0.0.1:8787 0.0.0.0:*\nLISTEN 0 128 [::1]:8787 [::]:*'
no lc 'LISTEN 0 128 0.0.0.0:8787 0.0.0.0:*'
no lc $'LISTEN 0 128 127.0.0.1:8787 0.0.0.0:*\nLISTEN 0 128 100.64.0.7:8787 0.0.0.0:*'
no lc ''

# ---- agent_state: the real settings_get classification
as_() { agent_state "$1" <<<"$2"; }
eq "$(as_ no '{"agents":[{"actor":"first-admin"}]}')" absent "a successful lookup without the agent is absent"
eq "$(as_ no '{"agents":[]}')" absent "an empty agents list is absent"
eq "$(as_ yes '{"agents":[{"actor":"lel-inbox"}]}')" present "agent and token file is present"
eq "$(as_ no '{"agents":[{"actor":"lel-inbox"}]}')" orphan "agent without token file is orphan"
eq "$(as_ empty '{"agents":[{"actor":"lel-inbox"}]}')" orphan "agent with an empty token file is orphan"
eq "$(as_ yes '{"agents":[]}')" stale "token file without agent is stale"
no as_ no '{"error":"forbidden"}'
no as_ no '{"agents":null}'
no as_ no 'not json'
no as_ no ''
no as_ maybe '{"agents":[]}'

# ---- serve_state: the full config, not just the handler paths
cfg() {   # cfg PATHS... -> the config this script makes for those mounts
  local p h='{}'
  for p in "$@"; do h=$(jq -c --arg p "$p" --arg b "http://$BOARD_ADDR" '. + {($p): {Proxy: ($b + $p)}}' <<<"$h"); done
  if [ "$h" = '{}' ]; then echo '{}'; return; fi
  jq -nc --arg k "$N:443" --argjson h "$h" '{TCP: {"443": {HTTPS: true}}, Web: {($k): {Handlers: $h}}, AllowFunnel: {($k): true}}'
}
OURS=$(cfg "${FUNNEL_PATHS[@]}")
ss_() { serve_state "$N" <<<"$1"; }
eq "$(ss_ '{}')" empty "no config is empty"
eq "$(ss_ '{"TCP":null,"Web":{},"AllowFunnel":{}}')" empty "null and empty sections are empty"
eq "$(ss_ "$OURS")" ours "exactly this script's config is ours"
no ss_ "$(jq -c '.Web[]["Handlers"]["/"] = {Proxy: "http://127.0.0.1:8787"}' <<<"$OURS")"           # the UI published
no ss_ "$(jq -c '.Web[]["Handlers"]["/mcp"].Proxy = "http://127.0.0.1:9999/mcp"' <<<"$OURS")"       # wrong listener
no ss_ "$(jq -c 'del(.Web[]["Handlers"]["/revoke"])' <<<"$OURS")"                                 # partial setup
no ss_ "$(jq -c --arg k "other.tail4aeb63.ts.net:443" '.Web[$k] = .Web[] | .AllowFunnel[$k] = true' <<<"$OURS")"  # other host
no ss_ "$(jq -c --arg k "$N:443" '.Web = {"baileyai.tail4aeb63.ts.net:8443": .Web[$k]}' <<<"$OURS")"   # other port
no ss_ "$(jq -c '.TCP["22"] = {TCPForward: "127.0.0.1:22"}' <<<"$OURS")"                          # extra TCP forward
no ss_ "$(jq -c '.AllowFunnel = {}' <<<"$OURS")"                                                  # served, not funnelled
no ss_ "$(jq -c '.Foreground = {"x": {}}' <<<"$OURS")"                                            # a foreground session
no ss_ '{"TCP":{"443":{"HTTPS":true}},"Web":{"baileyai.tail4aeb63.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:3000"}}}}}'
no ss_ ''
no ss_ 'not json'

# ---- expose_run with fake hooks: an in-memory host
reset() {
  BREAK_STATUS=; CALLS=(); MOUNTED=(); ENV_ISSUER=; FAIL_MOUNT=; FAIL_UNMOUNT=; FAIL_GUARD=; AGENT=0; TOK=0; PRE=
  MOUNT_THEN_FAIL=; STATUS_DOWN=; LOOKUP_FAIL=; ADD_FAIL=; ADD_NOFILE=
  CODES='{"/health":200,"/.well-known/oauth-protected-resource/mcp":200,"/mcp":401,"/":404,"/api/cards":404,"/settings":404}'
  TS=$TS_OK; SS=$SS_OK
}
hook_ts_status()     { echo "$TS"; }
hook_funnel_status() { [ -z "$STATUS_DOWN" ] || return 1; if [ -n "$PRE" ]; then echo "$PRE"; else cfg "${MOUNTED[@]}"; fi; }
hook_board_env()     { printf 'MILL_BOARD_HTTP=127.0.0.1:8787\n%s' "${ENV_ISSUER:+MILL_BOARD_ISSUER=$ENV_ISSUER}"; }
hook_listeners()     { echo "$SS"; }
hook_health()        { true; }
hook_guard()         { CALLS+=(guard); [ -z "$FAIL_GUARD" ]; }
hook_issuer_append() { CALLS+=(issuer); ENV_ISSUER=$1; }
hook_restart()       { CALLS+=(restart); }
hook_meta()          { jq -nc --arg i "$ENV_ISSUER" '{issuer: $i}'; }
hook_agent_state() {   # the real classifier over a settings_get-shaped body
  [ -z "$LOOKUP_FAIL" ] || return 1
  local a='[{"actor":"first-admin"}]'; [ "$AGENT" = 0 ] || a='[{"actor":"first-admin"},{"actor":"lel-inbox"}]'
  agent_state "$([ "$TOK" = 1 ] && echo yes || echo no)" <<<"{\"agents\":$a}"
}
hook_agent_add() { CALLS+=(agent); AGENT=1; [ -n "$ADD_NOFILE" ] || TOK=1; [ -z "$ADD_FAIL" ]; }
hook_mount() {   # MOUNT_THEN_FAIL: the mount lands but exits non-zero; STATUS_DOWN after it: status unreadable
  CALLS+=("mount $1")
  if [ "$1" = "$FAIL_MOUNT" ]; then [ -z "$MOUNT_THEN_FAIL" ] || MOUNTED+=("$1"); STATUS_DOWN=${BREAK_STATUS:-}; return 1; fi
  MOUNTED+=("$1")
}
hook_unmount() {
  local keep=() m
  CALLS+=("unmount $1"); [ "$1" != "$FAIL_UNMOUNT" ] || return 1
  for m in "${MOUNTED[@]}"; do [ "$m" = "$1" ] || keep+=("$m"); done
  MOUNTED=("${keep[@]}")
}
hook_code() { jq -r --arg p "$1" '.[$p] // 404' <<<"$CODES"; }
writes() { printf '%s\n' "${CALLS[@]}" | grep -cv '^$' || true; }
run() { expose_run >/dev/null 2>&1; }

reset; ok run
eq "${#MOUNTED[@]}" "${#FUNNEL_PATHS[@]}" "happy path mounts every inbox path"
eq "$(serve_state "$N" < <(hook_funnel_status))" ours "happy path leaves exactly our config"
eq "$ENV_ISSUER" "https://$N" "happy path sets the issuer"
eq "$AGENT" 1 "happy path mints the connector agent"

n=$(writes); ok run
eq "$(writes)" $((n + 1)) "a rerun only reinstalls the guard (no issuer, agent or mount)"

reset; FAIL_MOUNT=/token
if run; then echo "FAIL a mid-sequence mount failure passed"; fails=$((fails + 1)); fi
eq "${#MOUNTED[@]}" 0 "mid-sequence mount failure removes this run's mounts"
eq "$(printf '%s\n' "${CALLS[@]}" | grep -c '^unmount')" 4 "it unmounts exactly the 4 mounts made before /token"
eq "$(printf '%s\n' "${CALLS[@]}" | grep '^unmount' | head -n 1)" "unmount /consent" "newest first"

reset; CODES=$(jq -c '.["/settings"] = 200' <<<"$CODES")
if run; then echo "FAIL a published /settings passed"; fails=$((fails + 1)); fi
eq "${#MOUNTED[@]}" 0 "post-publish check failure removes every mount"

reset; CODES=$(jq -c '.["/mcp"] = 200' <<<"$CODES")
if run; then echo "FAIL an open /mcp passed"; fails=$((fails + 1)); fi
eq "${#MOUNTED[@]}" 0 "unauthenticated /mcp removes every mount"

reset; CODES=$(jq -c '.["/health"] = 200' <<<"$CODES"); FAIL_MOUNT=; FAIL_UNMOUNT=/mcp; CODES=$(jq -c '.["/"] = 200' <<<"$CODES")
out=$(expose_run 2>&1 || true)
grep -q "still public after undo" <<<"$out" && ! grep -q "nothing it added is public" <<<"$out" && echo "ok   a failed unmount is reported with the reset command" \
  || { echo "FAIL a failed unmount was not reported"; fails=$((fails + 1)); }

reset; PRE=$OURS; CODES=$(jq -c '.["/"] = 200' <<<"$CODES")
if run; then echo "FAIL a bad pre-existing config passed verify"; fails=$((fails + 1)); fi
eq "$(printf '%s\n' "${CALLS[@]}" | grep -c 'mount')" 0 "a config found in place is never unmounted"

for bad in "$(jq -c '.Web[]["Handlers"]["/"] = {Proxy: "http://127.0.0.1:8787"}' <<<"$OURS")" \
  '{"TCP":{"22":{"TCPForward":"127.0.0.1:22"}}}' "$(cfg /mcp /health)"; do
  reset; PRE=$bad
  if run; then echo "FAIL unexpected existing settings passed"; fails=$((fails + 1)); fi
  eq "$(writes)" 0 "unexpected existing settings refuse before any write"
done
reset; SS='LISTEN 0 128 0.0.0.0:8787 0.0.0.0:*'; no run; eq "$(writes)" 0 "a non-loopback listener refuses before any write"
reset; ENV_ISSUER=https://board.baileyfam.us; no run; eq "$(writes)" 0 "another issuer refuses before any write"
reset; TS='{"BackendState":"NeedsLogin","Self":{"DNSName":"baileyai.tail4aeb63.ts.net."}}'; no run; eq "$(writes)" 0 "tailscale logged out refuses"
reset; FAIL_GUARD=1; no run; eq "${#MOUNTED[@]}" 0 "a failed guard reinstall publishes nothing"

# ---- reconcile: a mount's exit code is not trusted
reset; FAIL_MOUNT=/token; MOUNT_THEN_FAIL=1
if run; then echo "FAIL a mount that landed but failed passed"; fails=$((fails + 1)); fi
eq "${#MOUNTED[@]}" 0 "a mount that changed state before failing is removed too"
eq "$(printf '%s\n' "${CALLS[@]}" | grep '^unmount' | head -n 1)" "unmount /token" "the failed-but-landed mount goes first"
eq "$(printf '%s\n' "${CALLS[@]}" | grep -c '^unmount')" 5 "it unmounts the 5 confirmed additions"
reset; FAIL_MOUNT=/token; BREAK_STATUS=1
out=$(expose_run 2>&1 || true)
grep -q "cannot read the Funnel status" <<<"$out" && ! grep -q "nothing it added is public" <<<"$out" \
  && echo "ok   an unreadable status after a failure is not reported as nothing public" \
  || { echo "FAIL unreadable status: $out"; fails=$((fails + 1)); }

# ---- credential: absent is not the same as unknown
mints() { printf '%s\n' "${CALLS[@]}" | grep -c '^agent$' || true; }
reset; AGENT=1; TOK=1; ok run; eq "$(mints)" 0 "an existing agent with its token file is kept"
reset; ok run; eq "$(mints)" 1 "a lookup that finds neither agent nor file mints once"
for k in LOOKUP_FAIL orphan stale ADD_FAIL ADD_NOFILE; do
  reset
  case $k in orphan) AGENT=1 ;; stale) TOK=1 ;; *) printf -v "$k" 1 ;; esac
  no run
  eq "${#MOUNTED[@]}" 0 "credential case $k publishes nothing"
  case $k in LOOKUP_FAIL|orphan|stale) eq "$(writes)" 0 "credential case $k refuses before any write" ;; esac
done

[ "$fails" -eq 0 ] && echo "all passed" || { echo "$fails failed"; exit 1; }
