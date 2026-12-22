#!/bin/bash
# #1894: run ONE builder session by hand on Hive, as the `lel` user, to prove docs/projects/let-em-loose/1894-builder-by-hand.md.
# One paid Claude turn (one `rusty_orch builder run`, 30-minute wall) on a throwaway toy repo and claim. Needs Nano's go
# for each run (given 2026-12-19 for the proof cards; re-confirmed 2026-12-22 on the #1894 decision card).
#
# Run on Hive in tmux as lel, with lel's user bus, from a directory holding this script,
# 1318-acp-handshake.py and the lens config (see 1894-builder-by-hand.md):
#   sudo -u lel -H env XDG_RUNTIME_DIR=/run/user/$(id -u lel) DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/$(id -u lel)/bus \
#     tmux new -s hive1894 'bash /home/lel/hive-1894-src/1894-hive-builder-run.sh; exec bash'
# Everything lives in $HOME/hive-1894; orch's state is /srv/lel/orch-state (the gateway's revoked list is under it).
# Never uses sudo. Stops (STOP:) before any paid call on any failed check; the one paid call is step 5.
set -euo pipefail
unset CDPATH ANTHROPIC_API_KEY ANTHROPIC_AUTH_TOKEN ANTHROPIC_BASE_URL
die() { echo "STOP: $*" >&2; exit 1; }

HERE=$(cd "$(dirname "$0")" && pwd)
TASK=${HIVE_TASK:-hive-1894}
[[ $TASK =~ ^hive-1894[a-z0-9-]*$ ]] || die "HIVE_TASK must start hive-1894"
BIN=${LEL_BIN:-/opt/lel/current/bin}
CFG=${LEL_CFG:-$HOME/builder-lens.json}
STATE=${LEL_ORCH_STATE:-/srv/lel/orch-state}
KID=${LEL_TOKEN_KID:-orch-20261216}
KEY=$HOME/.config/lel-orch/keys/$KID.pem
GATEWAY=${LEL_GATEWAY:-127.0.0.1:18412}
GWCFG=${LEL_GWCFG:-$HOME/.config/rusty-agent-gateway/claude.yaml}
WALL=1800
T=$HOME/$TASK; D=$T/bbp; SLOTS=$T/slots; SOCK=$T/mux.sock; OUT=$T/out; POLICY=$T/builder.toml
UNIT=lel-$TASK-mux
export PATH="$HOME/.local/bin:$PATH"

echo "=== 0. pre-flight $(date -u +%FT%TZ)"
[ "$(id -un)" = lel ] || die "run as lel (sudo -u lel -H ...)"
[ -n "${XDG_RUNTIME_DIR:-}" ] && [ -S "${XDG_RUNTIME_DIR}/bus" ] || die "no user bus: set XDG_RUNTIME_DIR=/run/user/\$(id -u) and DBUS_SESSION_BUS_ADDRESS"
for c in jq python3 git flock systemd-run systemctl node claude claude-agent-acp; do command -v "$c" >/dev/null || die "$c is not on PATH"; done
[ "$(node -p 'process.versions.node.split(".")[0]')" -ge 22 ] || die "claude-agent-acp needs node 22 or later"
for b in bbp rusty_orch lel-jail rusty-mux-server rusty-mux-ctl; do [ -x "$BIN/$b" ] || die "$BIN/$b is missing"; done
[ -f "$HERE/1318-acp-handshake.py" ] || die "1318-acp-handshake.py must sit next to this script"
[ -f "$KEY" ] || die "no orch signing key $KEY"
[ -f "$CFG" ] || die "no lens config $CFG"
[ -f "$STATE/tokens/revoked.jsonl" ] || die "no $STATE/tokens/revoked.jsonl (the gateway needs it)"
grep -qw landlock /sys/kernel/security/lsm || die "Landlock is not active"
ss -ltn | grep -q "$(printf '%s' "$GATEWAY" | sed 's/\./\\./g')" || die "nothing listens on $GATEWAY: the gateway is down"
# The gateway must watch the revoked list orch writes to; a builder's revocation goes to $STATE's.
WATCHED=$(sed -n 's/^[[:space:]]*revoked:[[:space:]]*"\([^"]*\)"[[:space:]]*$/\1/p' "$GWCFG" 2>/dev/null || true)
[ -n "$WATCHED" ] && [ "$(readlink -f "$WATCHED")" = "$(readlink -f "$STATE/tokens/revoked.jsonl")" ] \
  || die "the gateway watches '${WATCHED:-nothing}' ($GWCFG), not $STATE/tokens/revoked.jsonl (set LEL_GWCFG if its config is elsewhere)"
# Tie the listening gateway to that config: its process must name $GWCFG and have started after the file's last change.
GWPID=$(ss -ltnpH "sport = :${GATEWAY##*:}" 2>/dev/null | grep -o 'pid=[0-9]*' | head -1 | cut -d= -f2 || true)
[ -n "$GWPID" ] && [ -r "/proc/$GWPID/cmdline" ] || die "cannot identify the gateway process listening on $GATEWAY (it must run as lel)"
tr '\0' '\n' <"/proc/$GWPID/cmdline" | grep -qxF "$(readlink -f "$GWCFG")" || die "the gateway process $GWPID was not started with $GWCFG"
# Real process start: /proc/PID/stat field 22 (clock ticks since boot; strip "pid (comm) " first) plus boot time.
GWSTART=$(( $(awk '/^btime/{print $2}' /proc/stat) + $(sed 's/^.*) //' "/proc/$GWPID/stat" | awk '{print $20}') / $(getconf CLK_TCK) ))
[ "$(stat -c %Y "$GWCFG")" -le "$GWSTART" ] || die "$GWCFG changed after the gateway started: restart it so it watches the revoked list"
for d in builders wt; do [ ! -e "$STATE/$d" ] || die "$STATE/$d holds an earlier run's sessions: move it aside first (Nano's call)"; done
[ ! -e "$T" ] || die "$T exists: use another HIVE_TASK or remove it"
# The wall that binds is the config's, not $WALL (orch defaults to 2700 s when it is unset): require it, and one builder at a time.
jq -e --argjson w "$WALL" '(.builders.builder_wall_secs|type=="number") and .builders.builder_wall_secs <= $w and .builders.builders_per_claim == 1 and .builders.max_live_builders == 1' "$CFG" >/dev/null \
  || die "$CFG must set builders.builder_wall_secs <= $WALL, builders_per_claim 1 and max_live_builders 1: that is the authorised bound"
CHECK=$("$BIN/rusty_orch" lens check "$CFG")
ACCOUNT=$(sed -n 's/^claude[[:space:]].*ready if logged in as \([^[:space:]]*\).*/\1/p' <<<"$CHECK")
[ -n "$ACCOUNT" ] || die "lens check shows no ready Claude assertion"
claude auth status 2>&1 | grep -qF "$ACCOUNT" || die "claude is not logged in as the asserted account"
echo "pre-flight ok (claude asserted and logged in)"

mkdir -p "$OUT" "$SLOTS"
LOG=$OUT/script-$(date -u +%Y%m%dT%H%M%SZ).log
exec > >(tee -a "$LOG") 2>&1
ROOTS=()
for p in "$(npm prefix -g 2>/dev/null || true)" "$(dirname "$(dirname "$(readlink -f "$(command -v node)")")")" "$(dirname "$(dirname "$(readlink -f "$(command -v claude-agent-acp)")")")"; do
  case "$p" in ""|/usr|/usr/*|/bin|/lib|/lib64) ;; *) ROOTS+=("$p");; esac
done
READ=(); for p in "${ROOTS[@]}"; do READ+=(--read "$p"); done

echo "=== 1. mux server ($UNIT)"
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

echo "=== 2. free handshake (no token, no prompt)"
MODEL=$(jq -r '.providers.claude.model' "$CFG")
# pipefail: the handshake's own exit status counts, not just its marker line (its teardown can fail after the marker).
systemd-run --user --quiet --scope -p Delegate=yes python3 -I "$HERE/1318-acp-handshake.py" "$BIN/lel-jail" "$GATEWAY" "$MODEL" "$T/acp-check" "${ROOTS[@]}" \
  | tee "$OUT/handshake.txt" || die "the jailed handshake exited non-zero: see $OUT/handshake.txt"
grep -q '^handshake ok$' "$OUT/handshake.txt" || die "the jailed handshake failed: see $OUT/handshake.txt"
rm -rf "$T/acp-check"
read -r -p "Everything free passed. Type RUN to make the task and start ONE paid builder (anything else stops here): " GO || GO=
[ "$GO" = RUN ] || die "not confirmed: nothing was made and nothing paid ran"

echo "=== 3. toy repo, task, claim"
printf 'agents=1 validators=1\n' > "$SLOTS/capacity"
printf 'schema = 1\nlens = "builder"\nrole = "builder"\n' > "$POLICY"
mkdir -p "$T/repo"
printf '# toy\n' > "$T/repo/NOTES.md"
cat > "$T/brief.md" <<'BRIEF'
# Add one line (toy, #1894)
Add the single line `hive builder ran` to the end of NOTES.md. Change no other file and create no new file.
BRIEF
cp "$T/brief.md" "$T/repo/INTENT.md"
git -C "$T/repo" init -q && git -C "$T/repo" add -A
git -C "$T/repo" -c user.name=toy -c user.email=toy@invalid commit -q -m "toy: notes and intent"
BASE=$(git -C "$T/repo" rev-parse HEAD)
cat > "$T/profiles.json" <<'EOF2'
{"profiles":[{"name":"test","program":"/bin/sh","args":["-c","grep -q 'hive builder ran' NOTES.md"]}],
 "read_roots":["/bin","/usr","/lib","/lib64"],"env":[["PATH","/usr/bin:/bin"]],
 "limits":{"cpu_secs":300,"wall_secs":600,"memory_bytes":4294967296,"file_bytes":1073741824,"open_files":1024,"processes":4096},
 "tree":"sha256(git write-tree id)","test_paths":["tests/**"],"erosion":"off"}
EOF2
role() { printf '{"id":"%s","turn_order":%s,"post":["Claim","Evidence"],"write":["Diff","Candidate","Source"],"read_artifacts":["Brief","Diff","Candidate","TestReport","Log","Source"],"read_messages":"All","verdict_at":[],"final_decision":false,"consultable":false}' "$1" "$2"; }
printf '[%s,%s]\n' "$(role claude-builder 0)" "$(role architect 1)" > "$T/roster.json"
OPENED=$("$BIN/bbp" open --mode claims --dir "$D" --task "$TASK" --repo "$T/repo" --brief "$T/brief.md" --roster "$T/roster.json" --profiles "$T/profiles.json")
echo "$OPENED"; case "$OPENED" in *ejected*) die "bbp open was refused";; esac
"$BIN/bbp" assign --dir "$D" --task "$TASK" --role claude-builder --principal claude-builder --vendor claude
"$BIN/bbp" assign --dir "$D" --task "$TASK" --role architect --principal architect --vendor fixture
"$BIN/bbp" card --dir "$D" --task "$TASK" > "$OUT/card-before.json"
BRIEF_ID=$(jq -r .brief "$OUT/card-before.json"); [[ $BRIEF_ID =~ ^[0-9]+$ ]] || die "brief id is not a number: '$BRIEF_ID'"
TEXT='Card #1894 proof: add the line `hive builder ran` to the end of NOTES.md, as the brief says.'
CLAIM=$(printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fixture","version":"0"}}}' \
  '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
  "$(jq -cn --arg t "$TEXT" --argjson b "$BRIEF_ID" '{jsonrpc:"2.0",id:2,method:"tools/call",params:{name:"post",arguments:{op:"hive-1894",kind:"claim",text:$t,domains:["notes"],stakes:"low",reversible:true,deps:[],refs:["art:\($b)"]}}}')" \
  | env BBP_DIR="$D" BBP_TASK="$TASK" BBP_PRINCIPAL=architect BBP_SESSION=yes "$BIN/bbp" mcp \
  | tee "$OUT/claim.out" | jq -er 'select(.id==2).result.content[0].text|fromjson|.Posted')
[[ $CLAIM =~ ^[0-9]+$ ]] || die "the claim was refused: see $OUT/claim.out"
echo "claim $CLAIM"
SCOPE=$("$BIN/bbp" cgroup-scope --dir "$D"); mkdir "$CG/$SCOPE"
sessions() { "$BIN/rusty_orch" builder sessions "$CFG" --dir "$D" --task "$TASK" --state "$STATE" --claim "$CLAIM"; }
before=$(sessions) || die "builder sessions failed on the empty store"
[ -z "$before" ] || die "the store already holds sessions for claim $CLAIM"

echo "=== 4. ONE paid builder, ${WALL}s wall, from $(date -u +%FT%TZ)"
"$BIN/rusty_orch" builder run "$CFG" --bbp "$BIN/bbp" --dir "$D" --task "$TASK" --claim "$CLAIM" \
  --state "$STATE" --repo "$T/repo" --base "$BASE" --cgroup-parent "$CG/$SCOPE" --slots "$SLOTS" \
  --mux-ctl "$BIN/rusty-mux-ctl" --mux-socket "$SOCK" --jail "$BIN/lel-jail" "${READ[@]}" \
  --gateway "$GATEWAY" --token-key "$KEY" --token-kid "$KID" --lens-policy "$POLICY" \
  >"$OUT/row.json" 2>"$OUT/builder.err" </dev/null || echo "builder run exited non-zero: see $OUT/builder.err"

echo "=== 5. read back $(date -u +%FT%TZ)"
"$BIN/bbp" why    --dir "$D" --task "$TASK" --claim "$CLAIM" | tee "$OUT/why-claim.json" >/dev/null
"$BIN/bbp" verify --dir "$D" --task "$TASK" | tee "$OUT/verify-after.txt"
sessions | tee "$OUT/sessions.jsonl"
cat "$OUT/row.json"
M=$(jq -r .n "$OUT/row.json" 2>/dev/null || echo "")
[ -s "$STATE/builders/$CLAIM/$M/acp.log" ] && echo "acp.log present" || echo "FAIL: no acp.log"
[ -s "$OUT/sessions.jsonl" ] && jq -e 'select(.state=="stored" or .state=="failed")' "$OUT/sessions.jsonl" >/dev/null \
  && echo "LAUNCH PASS (a stored or failed persisted session; launch only, not a verified candidate)" || echo "LAUNCH FAIL"
systemctl --user stop "$UNIT" || true
echo "Send Claude only: $OUT/row.json fields (state, candidate, tokens) and the LAUNCH line. Do not rerun without Nano's go. Never upload $OUT whole."
