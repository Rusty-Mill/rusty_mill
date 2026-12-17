#!/bin/bash
# #1320: resume dedup-1320 at step 5 (builders), after Nano has reopened the claims to build.
#   tmux new -s s2 'bash ~/src/rusty_mill/docs/projects/let-em-loose/1320-stage1-resume.sh; exec bash'
# Steps 1-4 (open, question, design lens run) are done and are not repeated. Reads only until claim ids are typed.
# May be run again: a claim that already has a builder row (out/row-<id>.json) is refused, other Open claims build.
set -euo pipefail
unset CDPATH ANTHROPIC_API_KEY ANTHROPIC_AUTH_TOKEN ANTHROPIC_BASE_URL

SCRIPTS=$(cd -- "$(dirname -- "$0")" && pwd)       # docs/projects/let-em-loose
HERE=$SCRIPTS/1320                                 # inputs: profiles, roster, lens.json, lenses/
T=$HOME/run-1320; OUT=$T/out; D=$T/bbp; SLOTS=$T/slots; SOCK=$T/mux.sock; CFG=$T/lens.json
TASK=dedup-1320
UNIT=lel-$TASK-mux
BIN=/opt/lel/1d5613602896/bin
TC=/opt/lel/rust-1.98.1
NODE=$HOME/.nvm/versions/node/v24.21.0
SRC=/srv/lel/dedup-manager
BASE=8dcac919ee2a97f04f60355561da1d395bcb7cf5
HOLD=/srv/lel/dedup-manager-holdout
GOLDEN=$HOLD/golden/dedup-manager
SIGNED=70a2dd42422c98aec9dbc3dd3b6391115a89eb7cdc2be35d31aac18003fb393b
EXPECT_DIGEST=dfa3007ff417ccca46eeeff57a0e49934b048c8dd8ccca3bbc14718cf34fd9d1
GATEWAY=127.0.0.1:18412
KID=${LEL_TOKEN_KID:-orch-20261206}
KEY=$HOME/.config/lel-orch/keys/$KID.pem
STATE=${LEL_ORCH_STATE:-$HOME/lel-1412/orch-state}   # the gateway watches this state's revoked list
MAX_CALLS=150; MAX_SHADOW_USD=40; BUILDERS=3
export PATH=$NODE/bin:$TC/bin:$PATH

die() { echo "STOP: $*" >&2; exit 1; }
. "$SCRIPTS/1320-stage1-lib.sh"

# ---- 0. Pre-flight, read-only
[ "$(id -u)" != 0 ] || die "run as baileyrd, not root"
[ "$(hostname -s)" = "${LEL_HOST:-ai}" ] || die "not on ${LEL_HOST:-ai}"
for c in jq python3 git curl flock systemd-run systemctl node claude claude-agent-acp; do command -v "$c" >/dev/null || die "$c is not on PATH"; done
for b in bbp rusty_orch lel-jail rusty-mux-server rusty-mux-ctl; do [ -x "$BIN/$b" ] || die "$BIN/$b missing"; done
[ -x "$TC/bin/cargo" ] || die "toolchain $TC missing"
[ -d "$D" ] && [ -d "$T/repo" ] || die "no opened task under $T"
[ "$(ls "$D"/profiles/*.holdout/ | sed -n 's/\.json$//p')" = "$EXPECT_DIGEST" ] || die "holdout digest is not $EXPECT_DIGEST"
grep -q "$SIGNED" "$GOLDEN/SIGNOFF" || die "golden SIGNOFF is not the signed digest"
systemctl --user is-active -q rusty-agent-gateway || die "gateway service not active"
[ -f "$KEY" ] || die "no signing key $KEY"
[ -f "$STATE/tokens/revoked.jsonl" ] || die "no $STATE/tokens/revoked.jsonl"
[ ! -e "$STATE/wt" ] || die "$STATE/wt exists: move it aside first"
CHECK=$("$BIN/rusty_orch" lens check "$CFG")
for p in local local-high local-rebel; do grep -Eq "^$p[[:space:]].*[[:space:]]ready" <<<"$CHECK" || die "provider $p not ready"; done
ACCOUNT=$(sed -n 's/^claude[[:space:]].*ready if logged in as \([^[:space:]]*\).*/\1/p' <<<"$CHECK")
[ -n "$ACCOUNT" ] || die "no valid Claude no_overage assertion (lapses 2026-12-25)"
claude auth status 2>&1 | grep -qF "$ACCOUNT" || die "claude is not logged in as the asserted account"

# ---- 5a. Pick. A builder is admitted only on an Open claim.
echo "=== 5. design claims"
# The design claims: every claim that answers the question (claims_delta lists nothing without domain names).
Q=$(jq -r '.Posted // empty' "$OUT/seed.out")
[[ $Q =~ ^[0-9]+$ ]] || die "the question was refused: $OUT/seed.out"
REV=$("$BIN/bbp" card --dir "$D" --task "$TASK" | jq -r .rev)
: >"$OUT/claims.jsonl"
for i in $(seq 1 "$REV"); do
  "$BIN/bbp" why --dir "$D" --task "$TASK" --claim "$i" 2>/dev/null \
    | jq -c --argjson q "$Q" 'select(.body.answers == $q) | {claim, author, text: .body.text, status: .steps[-1].status, score: .steps[-1].score}' >>"$OUT/claims.jsonl" || true
done
jq -c '{claim,status,score,text:.text[0:140]}' "$OUT/claims.jsonl"
read -r -p "Claim ids to build, in order (up to $BUILDERS, space separated; empty stops): " -a CLAIMS
[ ${#CLAIMS[@]} -ge 1 ] && [ ${#CLAIMS[@]} -le $BUILDERS ] || die "no claims (or more than $BUILDERS) picked"
no_duplicates "${CLAIMS[@]}" || die "a claim id is listed twice"
for C in "${CLAIMS[@]}"; do
  claim_buildable "$C" || die "claim $C not buildable. Reopen first: $BIN/bbp human --dir $D --task $TASK claim $C reopen"
done

# ---- 1. Mux unit again
exec > >(tee -a "$OUT/script-$(date -u +%Y%m%dT%H%M%SZ).log") 2>&1
[ ! -e "$SOCK" ] || mv "$SOCK" "$SOCK.old.$(date +%s)"
ROOTS=("$NODE" "$TC"); READ=(); for p in "${ROOTS[@]}"; do READ+=(--read "$p"); done
! systemctl --user show-environment | grep -q '^ANTHROPIC_' || die "systemd user manager has an ANTHROPIC_ variable"
systemctl --user is-active -q "$UNIT" && die "$UNIT already running"
trap 'systemctl --user stop "$UNIT" 2>/dev/null || true' EXIT
systemd-run --user --quiet --unit "$UNIT" -p Delegate=yes --setenv=HOME="$HOME" "$BIN/rusty-mux-server" --no-state "$SOCK"
for _ in $(seq 100); do [ -S "$SOCK" ] && break; sleep 0.1; done
[ -S "$SOCK" ] || die "mux never bound $SOCK"
CG=/sys/fs/cgroup$(systemctl --user show -P ControlGroup "$UNIT")
[ -w "$CG/cgroup.procs" ] || die "$CG not delegated"
grep -qw memory "$CG/cgroup.controllers" || die "memory controller not delegated"
mkdir "$CG/mux"; for pid in $(cat "$CG/cgroup.procs"); do echo "$pid" >"$CG/mux/cgroup.procs"; done
echo +memory >"$CG/cgroup.subtree_control" || die "could not enable memory below $CG"
BRIEF=$("$BIN/bbp" card --dir "$D" --task "$TASK" | jq -r .brief)
mcp() { # principal tool arguments-json: the tool's text reply
  printf '%s\n' \
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"run-1320","version":"0"}}}' \
    '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
    "$(jq -cn --arg t "$2" --argjson a "$3" '{jsonrpc:"2.0",id:2,method:"tools/call",params:{name:$t,arguments:$a}}')" \
  | env BBP_DIR="$D" BBP_TASK="$TASK" BBP_PRINCIPAL="$1" BBP_SESSION=yes "$BIN/bbp" mcp \
  | jq -r 'select(.id==2).result.content[0].text'
}

# ---- Stop rules: calls, shadow, check_stops, lens_run live in the lib (tested offline).

SCOPE=$("$BIN/bbp" cgroup-scope --dir "$D"); mkdir "$CG/$SCOPE"
for C in "${CLAIMS[@]}"; do
  [[ $C =~ ^[0-9]+$ ]] || die "not a claim id: $C"
  check_stops   # an earlier run may already have hit a stop: no new builder until it is cleared
  claim_buildable "$C" || die "claim $C is no longer buildable"
  echo "=== 5. builder on claim $C $(date -u +%FT%TZ)"
  "$BIN/rusty_orch" builder run "$CFG" --bbp "$BIN/bbp" --dir "$D" --task "$TASK" --claim "$C" --state "$STATE" \
    --repo "$T/repo" --base "$BASE" --cgroup-parent "$CG/$SCOPE" --slots "$SLOTS" \
    --mux-ctl "$BIN/rusty-mux-ctl" --mux-socket "$SOCK" --jail "$BIN/lel-jail" "${READ[@]}" \
    --gateway "$GATEWAY" --token-key "$KEY" --token-kid "$KID" --lens-policy "$T/builder.toml" \
    >"$OUT/row-$C.json" 2>"$OUT/builder-$C.err" || echo "builder on $C failed: $OUT/builder-$C.err"
  /usr/bin/cp -r "$STATE/builders/$C" "$OUT/builders-$C" 2>/dev/null || true
  /usr/bin/find "$OUT/builders-$C" -type d -name claude -prune -exec rm -rf {} + 2>/dev/null || true
  if grep -rhs -E 'Permission denied|Operation not permitted' "$OUT/builders-$C" | head -5 | grep .; then
    read -r -p "Jail refusals above. Expected? Type CONTINUE: " a; [ "$a" = CONTINUE ] || die "unexpected jail refusal"
  fi
  check_stops
  # ---- 6. Build run, then the holdout candidate of the same code
  CAND=$(jq -r '.candidate // empty' "$OUT/row-$C.json")
  [ -n "$CAND" ] || { echo "claim $C: no candidate stored"; continue; }   # the runner exits 1 with nothing pending
  "$BIN/bbp" runner --dir "$D" --task "$TASK" --repo-path "$T/repo" --work "$T/work" | tee "$OUT/run-$C.json"
  ART=$(mcp holdout get_artifact "{\"id\":$CAND}"); echo "$ART" > "$OUT/candidate-$C.json"
  DIFFS=$(jq -c '[.. | (if type=="string" then (fromjson? // empty) else . end) | .. | objects | select(has("diffs")) | .diffs][0] // empty' <<<"$ART")
  [ -n "$DIFFS" ] || die "cannot read the diffs of candidate $CAND from $OUT/candidate-$C.json"
  mcp holdout put_artifact "$(jq -cn --arg o "hold-$C" --arg b "$BASE" --argjson d "$DIFFS" --argjson c "$C" \
    '{op:$o,kind:"candidate",base:$b,diffs:$d,claim:$c,suite:"holdout"}')" | tee "$OUT/holdout-$C.json"
  "$BIN/bbp" runner --dir "$D" --task "$TASK" --repo-path "$T/repo" --work "$T/work" | tee "$OUT/holdout-run-$C.json"
  check_stops
done

# ---- 7. Judge the reports, then read back
lens_run verdicts
echo "=== 7. read back"
"$BIN/bbp" card   --dir "$D" --task "$TASK" | tee "$OUT/card-after.json"
"$BIN/bbp" verify --dir "$D" --task "$TASK" | tee "$OUT/verify-after.txt"
for C in "${CLAIMS[@]}"; do "$BIN/bbp" why --dir "$D" --task "$TASK" --claim "$C" > "$OUT/why-$C.json"; done
"$BIN/bbp" inbox  --dir "$D" --task "$TASK" --json yes > "$OUT/inbox.json"
"$BIN/rusty_orch" lens record --bbp "$BIN/bbp" --dir "$D" --task "$TASK" --state "$STATE" | tee "$OUT/lens-record.txt"
for C in "${CLAIMS[@]}"; do "$BIN/rusty_orch" builder sessions "$CFG" --dir "$D" --task "$TASK" --state "$STATE" --claim "$C" > "$OUT/sessions-$C.jsonl" || true; done
echo "Done. Nothing was retried or deleted. Evidence: $OUT. Do not act on an escalated claim before the grounding audit (D155)."
