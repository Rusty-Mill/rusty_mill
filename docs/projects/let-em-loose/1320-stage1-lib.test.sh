#!/bin/bash
# Offline fixtures for 1320-stage1-lib.sh: stand-in binaries, no provider, host, model or network.
#   bash docs/projects/let-em-loose/1320-stage1-lib.test.sh
# Covers stop checks, evidence preservation, and the stage's shared meter wiring.
# The Rust store fixture tests durable combined admission without any launcher.
set -euo pipefail
HERE=$(cd -- "$(dirname -- "$0")" && pwd)
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
OUT=$W/out; BIN=$W/bin; D=$W/bbp; T=$W; TASK=t; CFG=$W/lens.json; STATE=$W/state
MAX_SHADOW_USD=1; mkdir -p "$OUT" "$BIN"
die() { echo "STOP: $*" >&2; exit 1; }   # callers that must survive run it in a subshell
. "$HERE/1320-stage1-lib.sh"
bad=0
ok()   { echo "ok   $1"; }
fail() { echo "FAIL $1"; bad=1; }
check() { # NAME WANT GOT
  if [ "$2" = "$3" ]; then ok "$1"; else fail "$1: got '$3', want '$2'"; fi
}
# Deterministic stand-ins: permit no real provider, host, or model command.
cat > "$BIN/bbp" <<'BBP'
#!/bin/bash
[ "${FAKE_INBOX_ERROR:-0}" = 0 ] || exit 1
printf '%s\n' "${FAKE_INBOX:-empty}"
BBP
cat > "$BIN/rusty_orch" <<'ORCH'
#!/bin/bash
set -eu
if [ "$3" = --help ]; then
  [ "${FAKE_LEGACY:-0}" != 0 ] || echo --call-meter-experiment
  exit 0
fi
case "$1:$2" in
  lens:run)
    [ "${FAKE_LENS_ERROR:-0}" = 0 ] || exit 1
    printf '%s\n' "$*" >> "$LOG"
    echo 'ended: Quiet'
    ;;
  builder:run)
    printf '%s\n' "$*" >> "$LOG"
    [ "${FAKE_BUILDER_ERROR:-0}" = 0 ] || exit 1
    echo '{}'
    ;;
  *) exit 44 ;;
esac
ORCH
chmod +x "$BIN"/*
export LOG="$W/launches"
: > "$LOG"

# 1. No builder rows must not make the shadow calculation fail under pipefail.
check "shadow with no builder rows is 0" 0 "$(shadow)"
out=$(check_stops) && ok "checks pass with no builders" || fail "checks with no builders: $out"
require_shared_meter && ok "known binary advertises shared meter" || fail "current binary refused"
if (FAKE_LEGACY=1 require_shared_meter >/dev/null 2>&1); then fail "legacy binary permitted"; else ok "legacy binary refused"; fi

# 2. Old stop checks still stop before a builder, including an inbox failure.
echo '{"tokens_in":1000000,"tokens_out":500000}' > "$OUT/row-3.json"
check "shadow sums builder rows" 14 "$(shadow)"
if (builder_run 2 >/dev/null 2>&1); then fail "shadow over the ceiling launched"; else ok "over-cap shadow refuses launch"; fi
rm "$OUT/row-3.json"
if (FAKE_INBOX=irreversible builder_run 2 >/dev/null 2>&1); then fail "irreversible claim launched"; else ok "late irreversible claim refuses launch"; fi
if (FAKE_INBOX_ERROR=1 builder_run 2 >/dev/null 2>&1); then fail "unreadable inbox launched"; else ok "unreadable inbox refuses launch"; fi
[ ! -s "$LOG" ] && ok "stop conditions invoked no launcher" || fail "stop conditions invoked the launcher"

# 3. Both runner types use the same new namespace, preserve evidence, and stop on refusal.
lens_run designs >"$W/lens.log" 2>&1 || fail "lens runner failed"
lens_run designs >"$W/lens.log" 2>&1 || fail "second lens runner failed"
[ -e "$OUT/lens-designs.2.out" ] && ok "repeat lens label preserves prior evidence" || fail "repeat lens clobbered its evidence"
builder_run 41 >"$W/builder.log" 2>/dev/null || fail "permitted builder refused"
check "successful builder leaves a row" '{}' "$(cat "$OUT/row-41.json")"
grep -q "lens run .* --experiment $CALL_METER_EXPERIMENT " "$LOG" && ok "lens shares persistent experiment" || fail "lens meter not bound"
grep -q "builder run .* --call-meter-experiment $CALL_METER_EXPERIMENT " "$LOG" && ok "builder shares persistent experiment" || fail "builder meter not bound"
if (FAKE_LENS_ERROR=1 lens_run refused >/dev/null 2>&1); then fail "lens failure treated as success"; else ok "lens failure stops"; fi
if (FAKE_BUILDER_ERROR=1 builder_run 42 >/dev/null 2>&1); then fail "builder failure treated as success"; else ok "builder failure stops"; fi
[ ! -e "$OUT/row-42.json" ] && ok "refused builder leaves no completed row" || fail "refusal created a row"

# 4. resume: claims are picked per claim, so a second resume is allowed
printf '%s\n' '{"claim":2,"status":"Open"}' '{"claim":3,"status":"Open"}' '{"claim":4,"status":"Dropped"}' > "$OUT/claims.jsonl"
claim_buildable 2 2>/dev/null && ok "an Open claim with no row is buildable" || fail "Open claim refused"
echo '{}' > "$OUT/row-3.json"
claim_buildable 2 2>/dev/null && ok "another builder's row does not block claim 2 (second resume)" || fail "second resume blocked"
claim_buildable 3 2>/dev/null && fail "a claim with a row is refused" || ok "a claim with a row is refused"
claim_buildable 4 2>/dev/null && fail "a Dropped claim is refused" || ok "a Dropped claim is refused"
claim_buildable 9 2>/dev/null && fail "an unknown claim is refused" || ok "an unknown claim is refused"
claim_buildable x 2>/dev/null && fail "a non-number is refused" || ok "a non-number is refused"
# duplicate ids and rows
no_duplicates 2 3 2>/dev/null && ok "distinct ids pass" || fail "distinct ids refused"
no_duplicates 2 2 2>/dev/null && fail "a repeated id is refused" || ok "a repeated id is refused"
row_free 2 2>/dev/null && ok "no row: free" || fail "free claim refused"
row_free 3 2>/dev/null && fail "a claim with a row is not free" || ok "a claim with a row is not free"
# Both entry points use the common pre-launch stop helper and refuse old binaries.
for entry in "$HERE/1320-stage1-run.sh" "$HERE/1320-stage1-resume.sh"; do
  grep -q '^  builder_run ' "$entry" && ! grep -q 'rusty_orch" builder run' "$entry" && ok "entry routes launch through shared policy" || fail "$entry bypasses shared policy"
  grep -q '^require_shared_meter$' "$entry" && ok "entry refuses old binary" || fail "$entry accepts old binary"
done
check "configured logical unit ceiling" 150 "$(jq .ceilings.task_calls "$HERE/1320/lens.json")"
# the resume script has no once-only guard left
grep -q 'resumes once' "$HERE/1320-stage1-resume.sh" && fail "resume still refuses a second run" || ok "resume has no once-only guard"
exit "$bad"
