#!/bin/bash
# #1892 / #2029: ONE live `rusty_orch builder start --live` on Hive, as the `lel` user. It takes Ready card #2029 on the
# board, opens BBP task card-2029, posts the claim and runs ONE paid builder (30-minute wall, one Claude turn).
# Runbook: docs/projects/let-em-loose/2029-live-start.md. Needs Nano's go for the run; the paid call is step 5 and only
# after you type RUN. Steps 0-4 make no Board or BBP write and no model call (they do write scratch files under
# ~/live-start-2029 and run a mux server in a systemd scope, stopped on exit). Never uses sudo; stops (STOP:) on a failed check.
#
# Run on Hive in tmux as lel (see the runbook for the sudo line). Required environment, no defaults:
#   LEL_BIN          directory with bbp, rusty_orch (built from main at or after 719d259), lel-jail, rusty-mux-server, rusty-mux-ctl
#   LEL_REPO         a clean git checkout of Rusty-Mill/rusty_mill at current main (the builder works from its HEAD)
#   LEL_BOARD_URL    http://127.0.0.1:<port> (or localhost, [::1]) only: a protected tunnel to the main Mill Board
#   LEL_BOARD_TOKEN  file holding a builder-role board token (never printed, never in any argv, never passed to bbp)
#   LEL_LIB_SHA256   the reviewed sha256 of 2029-live-start-lib.sh, checked before it is sourced (see the runbook)
#   LEL_COMMIT       the reviewed full 40-hex commit of rusty_mill; $LEL_REPO HEAD must equal it
#   LEL_PINS_SHA256  the reviewed sha256 of the LEL_PINS file itself, given out of band; checked at bootstrap and after RUN
#   LEL_PINS         a sha256sum file listing the reviewed binaries and configs: bbp, rusty_orch, lel-jail,
#                    rusty-mux-server, rusty-mux-ctl, the lens config, the gateway config and executable, and this directory's
#                    1318-acp-handshake.py, 2029-live-start-lib.sh and this script: exactly one `<sha256>  <canonical path>` line each.
#                    Made once by the person who built them and reviewed; `sha256sum -c` must pass.
set -euo pipefail
unset CDPATH ANTHROPIC_API_KEY ANTHROPIC_AUTH_TOKEN ANTHROPIC_BASE_URL
die() { echo "STOP: $*" >&2; exit 1; }
need() { [ -n "${!1:-}" ] || die "set $1 (see the header of this script)"; }
for v in LEL_BIN LEL_REPO LEL_BOARD_URL LEL_BOARD_TOKEN LEL_COMMIT LEL_PINS; do need "$v"; done

HERE=$(cd "$(dirname "$0")" && pwd)
# Bootstrap: the helper runs only if its digest matches the one given out of band (the runbook says how to start this script).
[[ ${LEL_LIB_SHA256:-} =~ ^[0-9a-f]{64}$ ]] || die "set LEL_LIB_SHA256 to the reviewed sha256 of 2029-live-start-lib.sh"
[ "$(sha256sum <"$HERE/2029-live-start-lib.sh" | cut -c1-64)" = "$LEL_LIB_SHA256" ] || die "2029-live-start-lib.sh is not the reviewed file"
[[ ${LEL_PINS_SHA256:-} =~ ^[0-9a-f]{64}$ ]] || die "set LEL_PINS_SHA256 to the reviewed sha256 of the pins file"
[ -f "$LEL_PINS" ] && [ "$(sha256sum <"$LEL_PINS" | cut -c1-64)" = "$LEL_PINS_SHA256" ] || die "$LEL_PINS is not the reviewed pins file"
# shellcheck source=2029-live-start-lib.sh
. "$HERE/2029-live-start-lib.sh"
loopback_url "$LEL_BOARD_URL" || die "LEL_BOARD_URL"
token_ok "$LEL_BOARD_TOKEN" || die "LEL_BOARD_TOKEN"
CARD=2029; PROJECT=let_em_loose; TASK=card-$CARD
BIN=$LEL_BIN
CFG=${LEL_CFG:-$HOME/builder-lens.json}
STATE=${LEL_ORCH_STATE:-/srv/lel/orch-state}
KID=${LEL_TOKEN_KID:-orch-20261216}
KEY=$HOME/.config/lel-orch/keys/$KID.pem
GATEWAY=${LEL_GATEWAY:-127.0.0.1:18412}
GWCFG=${LEL_GWCFG:-$HOME/.config/rusty-agent-gateway/claude.yaml}
WALL=1800
T=$HOME/live-start-$CARD; D=$T/bbp; SLOTS=$T/slots; SOCK=$T/mux.sock; OUT=$T/out; POLICY=$T/builder.toml
UNIT=lel-live-start-$CARD-mux
export PATH="$HOME/.local/bin:$PATH"

echo "=== 0. pre-flight $(date -u +%FT%TZ)"
[ "$(id -un)" = lel ] || die "run as lel (sudo -u lel -H ...)"
[ -n "${XDG_RUNTIME_DIR:-}" ] && [ -S "${XDG_RUNTIME_DIR}/bus" ] || die "no user bus: set XDG_RUNTIME_DIR=/run/user/\$(id -u) and DBUS_SESSION_BUS_ADDRESS"
for c in jq python3 git flock systemd-run systemctl node claude claude-agent-acp curl; do command -v "$c" >/dev/null || die "$c is not on PATH"; done
[ "$(node -p 'process.versions.node.split(".")[0]')" -ge 22 ] || die "claude-agent-acp needs node 22 or later"
for b in bbp rusty_orch lel-jail rusty-mux-server rusty-mux-ctl; do [ -x "$BIN/$b" ] || die "$BIN/$b is missing"; done
"$BIN/rusty_orch" builder start --help 2>&1 | grep -q -- '--live' || die "$BIN/rusty_orch has no 'builder start --live': build it from main at or after 719d259"
[ -f "$HERE/1318-acp-handshake.py" ] || die "1318-acp-handshake.py must sit next to this script"
for f in "$KEY" "$CFG" "$LEL_BOARD_TOKEN" "$STATE/tokens/revoked.jsonl"; do [ -f "$f" ] || die "no file $f"; done
[ -z "$(git -C "$LEL_REPO" status --porcelain)" ] || die "$LEL_REPO is not clean"
[ -f "$LEL_REPO/docs/projects/let-em-loose/README.md" ] || die "$LEL_REPO has no docs/projects/let-em-loose/README.md (is it current main?)"
[[ $LEL_COMMIT =~ ^[0-9a-f]{40}$ ]] || die "LEL_COMMIT must be a full 40-hex commit"
BASE=$(git -C "$LEL_REPO" rev-parse HEAD)
[ "$BASE" = "$LEL_COMMIT" ] || die "$LEL_REPO is at $BASE, not the reviewed $LEL_COMMIT"
grep -qw landlock /sys/kernel/security/lsm || die "Landlock is not active"
ss -ltn | grep -q "$(printf '%s' "$GATEWAY" | sed 's/\./\\./g')" || die "nothing listens on $GATEWAY: the gateway is down"
WATCHED=$(sed -n 's/^[[:space:]]*revoked:[[:space:]]*"\([^"]*\)"[[:space:]]*$/\1/p' "$GWCFG" 2>/dev/null || true)
[ -n "$WATCHED" ] && [ "$(readlink -f "$WATCHED")" = "$(readlink -f "$STATE/tokens/revoked.jsonl")" ] \
  || die "the gateway watches '${WATCHED:-nothing}' ($GWCFG), not $STATE/tokens/revoked.jsonl (set LEL_GWCFG if its config is elsewhere)"
GW0=$(gateway_id "$GATEWAY" "$GWCFG") || die "the gateway is not the one that watches $STATE/tokens/revoked.jsonl (set LEL_GWCFG if its config is elsewhere)"
GWEXE=${GW0##*|}   # addr|pid|start|cfg-mtime|exe: the exe path is last
REQUIRED=("$BIN/bbp" "$BIN/rusty_orch" "$BIN/lel-jail" "$BIN/rusty-mux-server" "$BIN/rusty-mux-ctl" "$CFG" "$GWCFG" "$GWEXE" \
  "$HERE/1318-acp-handshake.py" "$HERE/2029-live-start-lib.sh" "$HERE/$(basename "$0")")
verify_pins "$LEL_PINS" "${REQUIRED[@]}" || die "a binary, config or script differs from $LEL_PINS"
for d in builders wt; do [ ! -e "$STATE/$d" ] || die "$STATE/$d holds an earlier run's sessions: move it aside first (Nano's call)"; done
[ ! -e "$T" ] || die "$T exists: remove it or move it aside first"
jq -e --argjson w "$WALL" '(.builders.builder_wall_secs|type=="number") and .builders.builder_wall_secs <= $w and .builders.builders_per_claim == 1 and .builders.max_live_builders == 1' "$CFG" >/dev/null \
  || die "$CFG must set builders.builder_wall_secs <= $WALL, builders_per_claim 1 and max_live_builders 1: that is the authorised bound"
CHECK=$("$BIN/rusty_orch" lens check "$CFG")
ACCOUNT=$(sed -n 's/^claude[[:space:]].*ready if logged in as \([^[:space:]]*\).*/\1/p' <<<"$CHECK")
[ -n "$ACCOUNT" ] || die "lens check shows no ready Claude assertion"
claude auth status 2>&1 | grep -qF "$ACCOUNT" || die "claude is not logged in as the asserted account"
echo "pre-flight ok (base $BASE)"

mkdir -p "$OUT" "$SLOTS" "$D"   # empty BBP dir: bbp cgroup-scope needs it to exist; no task or record is written
LOG=$OUT/script-$(date -u +%Y%m%dT%H%M%SZ).log
exec > >(tee -a "$LOG") 2>&1
ROOTS=()
for p in "$(npm prefix -g 2>/dev/null || true)" "$(dirname "$(dirname "$(readlink -f "$(command -v node)")")")" "$(dirname "$(dirname "$(readlink -f "$(command -v claude-agent-acp)")")")"; do
  case "$p" in ""|/usr|/usr/*|/bin|/lib|/lib64) ;; *) ROOTS+=("$p");; esac
done
READ=(); for p in "${ROOTS[@]}"; do READ+=(--read "$p"); done

echo "=== 1. free dry run of the start (reads the board, writes nothing)"
START_COMMON=(--card "$CARD" --board "$LEL_BOARD_URL" --project "$PROJECT" --token-file "$LEL_BOARD_TOKEN")
"$BIN/rusty_orch" builder start "${START_COMMON[@]}" --dry-run | tee "$OUT/plan.json" | jq -e --arg t "$TASK" '.task == $t' >/dev/null \
  || die "the dry run did not plan task $TASK: card #$CARD must be Ready, unclaimed, design-approved, with no hold tag"
# What the operator is shown and approves, kept in variables (never re-read from the file after the wait for RUN).
read -r PLAN_ID PLAN_REV PLAN_SHA < <(plan_binding "$OUT/plan.json") || die "unusable dry-run plan"
echo "plan ok: task $TASK, card id $PLAN_ID, revision $PLAN_REV, brief sha256 $PLAN_SHA"

echo "=== 2. mux server ($UNIT)"
! systemctl --user show-environment | grep -q '^ANTHROPIC_' || die "the user manager has an ANTHROPIC_ variable: unset it first"
systemctl --user is-active -q "$UNIT" && die "$UNIT is already running"
trap 'systemctl --user stop "$UNIT" 2>/dev/null || true' EXIT
systemd-run --user --quiet --unit "$UNIT" -p Delegate=yes --setenv=HOME="$HOME" "$BIN/rusty-mux-server" --no-state "$SOCK"
for _ in $(seq 100); do [ -S "$SOCK" ] && break; sleep 0.1; done
[ -S "$SOCK" ] || die "the mux server never bound $SOCK: journalctl --user -u $UNIT"
CG=/sys/fs/cgroup$(systemctl --user show -P ControlGroup "$UNIT")
[ -w "$CG/cgroup.procs" ] || die "$CG is not delegated to lel"
grep -qw memory "$CG/cgroup.controllers" || die "the user manager does not delegate the memory controller"
mkdir "$CG/mux"
for pid in $(cat "$CG/cgroup.procs"); do echo "$pid" >"$CG/mux/cgroup.procs"; done
echo +memory >"$CG/cgroup.subtree_control" || die "could not enable memory below $CG"
SCOPE=$("$BIN/bbp" cgroup-scope --dir "$D"); mkdir "$CG/$SCOPE"

echo "=== 3. free handshake (no token, no prompt)"
MODEL=$(jq -r '.providers.claude.model' "$CFG")
systemd-run --user --quiet --scope -p Delegate=yes python3 -I "$HERE/1318-acp-handshake.py" "$BIN/lel-jail" "$GATEWAY" "$MODEL" "$T/acp-check" "${ROOTS[@]}" \
  | tee "$OUT/handshake.txt" || die "the jailed handshake exited non-zero: see $OUT/handshake.txt"
grep -q '^handshake ok$' "$OUT/handshake.txt" || die "the jailed handshake failed: see $OUT/handshake.txt"
rm -rf "$T/acp-check"

echo "=== 4. inputs for the start"
printf 'agents=1 validators=1\n' > "$SLOTS/capacity"
printf 'schema = 1\nlens = "builder"\nrole = "builder"\n' > "$POLICY"
cat > "$T/profiles.json" <<'EOF2'
{"profiles":[{"name":"test","program":"/bin/sh","args":["-c","grep -q 'Live-start proof: a builder started from a card, 2026-12-28.' docs/projects/let-em-loose/README.md"]}],
 "read_roots":["/bin","/usr","/lib","/lib64"],"env":[["PATH","/usr/bin:/bin"]],
 "limits":{"cpu_secs":300,"wall_secs":600,"memory_bytes":4294967296,"file_bytes":1073741824,"open_files":1024,"processes":4096},
 "tree":"sha256(git write-tree id)","test_paths":["tests/**"],"erosion":"off"}
EOF2
role() { printf '{"id":"%s","turn_order":%s,"post":["Claim","Evidence"],"write":["Diff","Candidate","Source"],"read_artifacts":["Brief","Diff","Candidate","TestReport","Log","Source"],"read_messages":"All","verdict_at":[],"final_decision":false,"consultable":false}' "$1" "$2"; }
printf '[%s,%s]\n' "$(role claude-builder 0)" "$(role architect 1)" > "$T/roster.json"
read -r -p "Free checks passed. Type RUN to start ONE paid builder on card #$CARD, id $PLAN_ID, revision $PLAN_REV, brief $PLAN_SHA (anything else stops here, nothing was written): " GO || GO=
[ "$GO" = RUN ] || die "not confirmed: no Board or BBP write and no paid call happened (scratch files stay in $T)"
# Everything may have changed during the wait for RUN: check again, right before the first Board write.
GW1=$(gateway_id "$GATEWAY" "$GWCFG") || GW1=
final_gate "$LEL_REPO" "$LEL_COMMIT" "$LEL_PINS" "$LEL_PINS_SHA256" "$LEL_BOARD_TOKEN" "$GW0" "$GW1" "${REQUIRED[@]}" \
  || die "something changed while waiting for RUN: nothing was claimed or paid; scratch stays in $T"

echo "=== 5. LIVE start, ONE paid builder, ${WALL}s wall, from $(date -u +%FT%TZ)"
# The live start re-reads the card and refuses, before the take, any id, revision or brief other than the one shown above.
RUSTY_ORCH_LIVE_START=1 "$BIN/rusty_orch" builder start "$CFG" "${START_COMMON[@]}" --live --expect-id "$PLAN_ID" --expect-rev "$PLAN_REV" --expect-brief-sha256 "$PLAN_SHA" \
  --roster "$T/roster.json" --profiles "$T/profiles.json" \
  --bbp "$BIN/bbp" --dir "$D" --state "$STATE" --repo "$LEL_REPO" --base "$BASE" --cgroup-parent "$CG/$SCOPE" --slots "$SLOTS" \
  --mux-ctl "$BIN/rusty-mux-ctl" --mux-socket "$SOCK" --jail "$BIN/lel-jail" "${READ[@]}" \
  --gateway "$GATEWAY" --token-key "$KEY" --token-kid "$KID" --lens-policy "$POLICY" \
  >"$OUT/row.json" 2>"$OUT/start.err" </dev/null || echo "builder start exited non-zero: see $OUT/start.err"

echo "=== 6. read back $(date -u +%FT%TZ)"
"$BIN/bbp" card --dir "$D" --task "$TASK" | tee "$OUT/card-after.json" >/dev/null || echo "no BBP task $TASK"
"$BIN/rusty_orch" builder sessions "$CFG" --dir "$D" --task "$TASK" --state "$STATE" | tee "$OUT/sessions.jsonl"
cat "$OUT/row.json"
# The bearer goes to curl on stdin as a config line (printf is a builtin), never in argv, env or a log. -q skips ~/.curlrc,
# --noproxy keeps it off any proxy; token_ok already proved the token cannot break out of the quoted value.
{ printf 'header = "Authorization: Bearer '; tr -d '\r\n' <"$LEL_BOARD_TOKEN"; printf '"\n'; } \
  | curl -q -fsS --noproxy '*' --max-time 30 --config - -X POST "$LEL_BOARD_URL/api/card_get" -H 'Content-Type: application/json' \
  -d "{\"id\":\"$CARD\"}" | jq '{number: .card.number, column: .card.column, claim: .card.claim, rev: .card.rev}' | tee "$OUT/board-after.json"
jq -e '.claim != null' "$OUT/board-after.json" >/dev/null \
  && echo "CARD CLAIMED (see the column in $OUT/board-after.json)" || echo "CARD NOT CLAIMED: see $OUT/start.err and the board"
systemctl --user stop "$UNIT" || true
echo "Send Claude only: $OUT/board-after.json, $OUT/row.json fields (state, candidate, tokens) and the CARD line. Do not rerun without Nano's go. Never upload $OUT whole."
