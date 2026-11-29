# shellcheck shell=bash
# Checks and the publish flow for 1645-expose-inbox.sh. Sourced; defines functions only, no side effects.
# Every check prints why it refuses on stderr and returns 1. Tested by 1645-funnel-lib.test.sh with fakes.

# The only paths Funnel publishes: MCP, health and the OAuth routes claude.ai sign-in needs
# (rusty_oauth_server endpoints.rs PATHS; a mount also serves paths below it, which covers the
# `/mcp` aliases of the two metadata routes). The UI, /api and settings stay off the internet.
FUNNEL_PATHS=(/mcp /health /authorize /consent /token /register /revoke
  /.well-known/oauth-authorization-server /.well-known/oauth-protected-resource)
BOARD_ADDR=127.0.0.1:8787
CONNECTOR_AGENT=lel-inbox   # the connector's own credential (D268 deploy); never the bootstrap admin token

frefuse() { echo "refused: $*" >&2; return 1; }

# ts_name < `tailscale status --json`: this node's MagicDNS name without the trailing dot.
ts_name() {
  local n
  n=$(jq -r '.Self.DNSName // empty') || return 1
  n=${n%.}
  [[ $n =~ ^[a-z0-9-]+\.[a-z0-9.-]+\.ts\.net$ ]] || frefuse "'$n' is not a ts.net name" || return 1
  printf '%s\n' "$n"
}

# issuer_action WANT < board.env: `keep` (already WANT) or `append` (absent). Any other value is refused:
# this script never overwrites it (OAuth grants are bound to the issuer on first start).
issuer_action() {
  local want=$1 have
  have=$(sed -n 's/^MILL_BOARD_ISSUER=//p' | tail -n 1)
  if [ -z "$have" ]; then echo append; return 0; fi
  if [ "$have" = "$want" ]; then echo keep; return 0; fi
  frefuse "board.env has MILL_BOARD_ISSUER '$have', not '$want'; left as it is"
}

# listener_check < `ss -Hltn '( sport = :8787 )'`: something listens on the board's port, and only on loopback.
listener_check() {
  local lines bad
  lines=$(awk '{print $4}')
  [ -n "$lines" ] || frefuse "nothing listens on ${BOARD_ADDR##*:}" || return 1
  bad=$(grep -vxE '(127\.0\.0\.1|\[::1\]):'"${BOARD_ADDR##*:}" <<<"$lines" || true)
  [ -z "$bad" ] || frefuse "the board's port is also open on: $(tr '\n' ' ' <<<"$bad")"
}

# agent_state FILE < settings_get JSON -> present | absent | orphan | stale. FILE is the token file's state
# (yes | empty | no). A body that is not an object with an `agents` array is refused, never read as absent.
agent_state() {
  local file=$1 has
  has=$(jq -r --arg a "$CONNECTOR_AGENT" 'if (.agents | type) == "array" then any(.agents[]; .actor == $a) else error("no agents array") end' \
    2>/dev/null) || frefuse "settings_get did not answer with an agents list" || return 1
  case $has/$file in
    true/yes) echo present ;; false/no) echo absent ;; true/empty|true/no) echo orphan ;; false/yes|false/empty) echo stale ;;
    *) frefuse "cannot classify agent '$has' with token file '$file'"; return 1 ;;
  esac
}

# serve_state NAME < `tailscale funnel status --json` -> empty | ours. `ours` is exactly this script's
# config and nothing else: TCP 443 as HTTPS only, one web host NAME:443 whose handlers are FUNNEL_PATHS each
# proxied to the same path on BOARD_ADDR, and Funnel allowed for NAME:443 only. Anything else is refused.
serve_state() {
  local name=$1 cfg want
  cfg=$(cat)
  [ -n "$cfg" ] || frefuse "empty Funnel status" || return 1
  jq -e 'type == "object"' <<<"$cfg" >/dev/null 2>&1 || frefuse "Funnel status is not a JSON object" || return 1
  if jq -e '[to_entries[] | select(.value != null and .value != {} and .value != [] and .value != false)] | length == 0' \
    <<<"$cfg" >/dev/null; then
    echo empty; return 0
  fi
  want=$(printf '%s\n' "${FUNNEL_PATHS[@]}" | jq -R . | jq -sc --arg h "$name:443" --arg b "http://$BOARD_ADDR" '{
      TCP: {"443": {HTTPS: true}},
      Web: {($h): {Handlers: (map({key: ., value: {Proxy: ($b + .)}}) | from_entries)}},
      AllowFunnel: {($h): true}}')
  jq -e --argjson w "$want" 'with_entries(select(.value != null and .value != {} and .value != [] and .value != false)) == $w' \
    <<<"$cfg" >/dev/null || frefuse "this node already serves or funnels something else: $(jq -c . <<<"$cfg")" || return 1
  echo ours
}

# expose_run: the publish flow. The caller defines the hooks:
#   reads:  hook_ts_status, hook_funnel_status, hook_board_env, hook_listeners, hook_health,
#           hook_agent_state (prints agent_state; exit != 0 when the lookup itself failed)
#   writes: hook_guard, hook_issuer_append ISSUER, hook_restart, hook_mount PATH, hook_unmount PATH,
#           hook_agent_add (stores its token, prints nothing)
#   checks: hook_meta (prints the board's AS metadata for NAME), hook_code PATH (HTTP code over https://NAME)
# Every read and refusal comes before the first write. A mount's exit code is not trusted: after any failure from
# the first mount on, the live Funnel status is reconciled against the pre-flight snapshot (expose_reconcile),
# so a failed run never leaves a partial public setup. Exposure found in place is never touched.
expose_run() {
  local ts name issuer state action cred p
  ts=$(hook_ts_status) || frefuse "cannot read tailscale status" || return 1
  [ "$(jq -r .BackendState <<<"$ts")" = Running ] || frefuse "tailscale is not running and logged in" || return 1
  name=$(ts_name <<<"$ts") || return 1
  issuer=https://$name
  state=$(hook_funnel_status | serve_state "$name") || return 1
  action=$(hook_board_env | issuer_action "$issuer") || return 1
  hook_listeners | listener_check || return 1
  hook_health || frefuse "the inbox board is not healthy on $BOARD_ADDR" || return 1
  cred=$(credential_check) || return 1
  echo "pre-flight ok: node $name, funnel $state, issuer $action, agent $cred"

  hook_guard || frefuse "guard reinstall failed; nothing published" || return 1
  if [ "$action" = append ]; then
    hook_issuer_append "$issuer" && hook_restart || frefuse "setting the issuer failed; nothing published" || return 1
  fi
  [ "$(hook_meta | jq -r '.issuer // empty' 2>/dev/null)" = "$issuer" ] \
    || frefuse "the board's OAuth issuer is not $issuer; nothing published" || return 1
  if [ "$cred" = absent ]; then expose_mint || return 1
  else echo "agent $CONNECTOR_AGENT exists; its credential is kept"
  fi

  if [ "$state" = empty ]; then
    for p in "${FUNNEL_PATHS[@]}"; do
      hook_mount "$p" || { echo "mount $p failed" >&2; expose_reconcile "$name"; return 1; }
    done
  fi
  if ! { [ "$(hook_funnel_status | serve_state "$name")" = ours ] && expose_verify; }; then
    if [ "$state" = empty ]; then expose_reconcile "$name"
    else echo "the config was in place before this run and is left as it is; 'sudo tailscale funnel reset' removes it" >&2
    fi
    return 1
  fi
  echo "published: $issuer/mcp"
}

# credential_check (read only, part of the pre-flight) -> present | absent. A failed lookup or a half-present
# credential (orphan: agent without token file; stale: token file without agent) is refused before any write.
credential_check() {
  local s
  s=$(hook_agent_state) || frefuse "cannot tell whether agent $CONNECTOR_AGENT exists; nothing changed" || return 1
  case $s in
    present|absent) echo "$s" ;;
    orphan) frefuse "agent $CONNECTOR_AGENT exists but its token file is missing: rotate it in Settings; nothing changed" ;;
    stale) frefuse "a $CONNECTOR_AGENT token file exists but the agent does not: check Settings and move the file aside; nothing changed" ;;
    *) frefuse "unknown credential state '$s'; nothing changed" ;;
  esac
}

# expose_mint: mint the connector agent (pre-flight said absent), then require the lookup to say present; any
# other result is unknown and stops the run before anything is published. Never retried or rotated here.
expose_mint() {
  hook_agent_add || frefuse "minting $CONNECTOR_AGENT failed or is unknown: check Settings before a rerun; nothing published" || return 1
  [ "$(hook_agent_state 2>/dev/null)" = present ] \
    || frefuse "after minting, $CONNECTOR_AGENT is not confirmed with its token file: check Settings; nothing published"
}

# expose_verify: over the public name, health and sign-in metadata answer, /mcp asks for sign-in, and the
# UI, /api and settings are not published.
expose_verify() {
  local p
  [ "$(hook_code /health)" = 200 ] || frefuse "/health does not answer over Funnel" || return 1
  [ "$(hook_code /.well-known/oauth-protected-resource/mcp)" = 200 ] \
    || frefuse "protected-resource metadata does not answer (a 403 means Funnel did not pass the ts.net Host)" || return 1
  [ "$(hook_code /mcp)" = 401 ] || frefuse "/mcp should ask for sign-in (401)" || return 1
  for p in / /api/cards /settings; do
    [ "$(hook_code "$p")" = 404 ] || frefuse "$p is published; only the inbox paths should be" || return 1
  done
}

# expose_reconcile NAME: called only when the pre-flight Funnel snapshot was empty, so every handler on NAME:443
# that is one of FUNNEL_PATHS proxied to the board is this run's addition. Read the live status, remove exactly
# those (newest first), read it again, and say "nothing public" only when it is empty. Anything else, including a
# status that cannot be read, is reported with the reset command.
expose_reconcile() {
  local name=$1 cfg added p
  if ! cfg=$(hook_funnel_status) || ! jq -e 'type == "object"' <<<"$cfg" >/dev/null 2>&1; then
    echo "cannot read the Funnel status to undo this run: run 'sudo tailscale funnel reset' now" >&2; return 1
  fi
  added=$(printf '%s\n' "${FUNNEL_PATHS[@]}" | jq -R . | jq -sr --argjson c "$cfg" --arg h "$name:443" --arg b "http://$BOARD_ADDR" \
    '($c.Web[$h].Handlers // {}) as $hs | reverse[] | select($hs[.].Proxy == ($b + .))')
  for p in $added; do hook_unmount "$p" || echo "unmount $p failed" >&2; done
  if [ "$(hook_funnel_status | serve_state "$name" 2>/dev/null)" = empty ]; then
    echo "removed this run's Funnel mounts (${added//$'\n'/ }): nothing it added is public" >&2; return 0
  fi
  echo "still public after undo: $(hook_funnel_status 2>/dev/null | jq -c . 2>/dev/null); run 'sudo tailscale funnel reset' now" >&2
  return 1
}
