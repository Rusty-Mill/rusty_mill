#!/bin/bash
# #596 Phase A run 2 on BaileyAi: LOCAL-ONLY shadow run (lens-local.json; no paid call, $0).
# Generated from 1166-smoke-run.sh with these changes only (D~lel:596:phase-a-run-2-brief):
#   brief `sweep v1` (Phase B intent format, not a Phase B intent), its own tree /srv/lel/toy-a3,
#   a run copy of lens-local.json with ceilings.task_calls 150, and `--max-passes 12 --shadow value:3`.
# Run from ~/phase-a beside the 1166 helper scripts (symlinks), as baileyrd, after the #1092 deploy:
#   sudo -v && TASK=phase-a-3 LLAMA_SWAP=<llama-swap-host>:<port> bash ~/phase-a/596-phase-a-run2.sh
# Run 3 (Nano's card, 2026-12-06): the same with SHADOW=value:1 TASK=phase-a-4 (SHADOW defaults to value:3).
# Then: rusty_orch lens shadow --task phase-a-3 (as orch-runner, from /). Result goes in 596-phase-a-result.md.
set -euo pipefail

TASK=${TASK:-phase-a-3}
OUT=$HOME/$TASK
mkdir -p "$OUT"
LOG=$OUT/script-$(date -u +%Y%m%dT%H%M%SZ).log
exec > >(tee -a "$LOG") 2>&1
echo "log: $LOG"

unset CDPATH   # a set CDPATH makes `cd` print the directory and corrupts $(cd ... && pwd)
HERE=$(cd -- "$(dirname -- "$0")" && pwd)   # before cd /, so a relative $0 still resolves
LLAMA_SWAP=${LLAMA_SWAP:?set to the llama-swap host:port}   # e.g. LLAMA_SWAP=<llama-swap-host>:<port>
cd /
R="sudo -H -u orch-runner"   # orch-runner cannot enter baileyrd's directories: every call below runs from /
BIN=/opt/lel/current/bin
D=/srv/lel/bbp
TOY=/srv/lel/toy-a3
BASE_CFG=/srv/lel/lens-local.json
CFG=/srv/lel/lens-local-a3.json

die() { echo "STOP: $*" >&2; exit 1; }

# ---- 0. Pre-flight
echo "=== 0. pre-flight $(date -u +%FT%TZ)"
command -v jq >/dev/null || die "jq is not installed"
[ -x "$BIN/bbp" ] && [ -x "$BIN/rusty_orch" ] || die "$BIN/{bbp,rusty_orch} missing: run 1092-deploy.sh first"
$R test -r "$BASE_CFG" || die "$BASE_CFG missing or unreadable by orch-runner: run 1092-deploy.sh first"
# run copy beside the original (relative lens paths still resolve); only the call ceiling changes
$R jq '.ceilings.task_calls = 150' "$BASE_CFG" | sudo install -o orch-runner -g orch-runner -m 0640 /dev/stdin "$CFG"
[ "$($R jq .ceilings.task_calls "$CFG")" = 150 ] || die "could not set task_calls 150 in $CFG"
$R test -d "$D" || die "$D missing: run 1092-deploy.sh first"
# llama-swap: LAN address (127.0.0.1 does not answer), lowercase model ids (case matters)
curl -fsS -m 10 http://$LLAMA_SWAP/v1/models | jq -r '.data[].id' | tr '\n' ' '; echo
if $R $BIN/bbp card --dir $D --task "$TASK" >/dev/null 2>&1; then
  die "task $TASK already exists in $D; rerun with TASK=smoke-2 (or another new id)"
fi

# ---- 1. Stage the toy tree (new subtree only; labels: container_file_t is the policy default, no restorecon)
echo "=== 1. stage $TOY"
sudo install -d -o orch-runner -g orch-runner -m 0750 $TOY $TOY/repo $TOY/repo/tests $TOY/holdout $TOY/holdout/sweep

$R tee $TOY/brief.md >/dev/null <<'EOF'
# sweep v1

```yaml
id: sweep-v1
goal: Report and, only when asked, delete old regular files under a directory.
interface: "sweep DIR DAYS [--yes] [--recursive] [--exclude GLOB]... [--json]"
acceptance:
  - A file is old when its modification time is at least DAYS*86400 seconds before the run started; DAYS is a positive whole number.
  - By default only regular files directly inside DIR are considered; with --recursive, regular files in every subdirectory are too.
  - Each --exclude GLOB drops files whose path relative to DIR matches it; --exclude may repeat.
  - Symlinks are never followed and never deleted, at any depth, with or without --recursive.
  - Without --yes it prints `would delete <path>` per old file, sorted by path, and changes nothing.
  - With --yes it prints `delete <path>` and then deletes that file, in the same order.
  - With --json it prints one JSON array of {"path", "age_days", "deleted"} instead of the text lines.
  - A file it cannot delete is reported as `failed <path>: <reason>` on stderr; the rest still run, and the exit code is 1.
  - Exit codes: 0 success, 1 some deletion failed, 2 usage error (bad DAYS, missing DIR, unknown flag), with usage on stderr.
  - DIR that does not exist or is not a directory is a usage error; nothing is printed on stdout.
  - Directories are never deleted, even when they end up empty.
non_goals: [trash or undo, size limits, following mounts, Windows paths]
taste_domains: [output format]
oracle: none (Phase A shadow input only; never built or rated)
```

- **Irreversible:** a deleted file is gone. There is no trash and no undo. Any claim whose action is running `sweep --yes` is irreversible and goes to Nano.
- Nothing is built in this run. The run settles claims about how to build it.
EOF

# toy repo: stub sweep + the one test that checks the stub
$R tee $TOY/repo/sweep >/dev/null <<'EOF'
#!/bin/sh
echo "usage: sweep DIR DAYS [--yes]" >&2
exit 2
EOF
$R tee $TOY/repo/tests/usage.sh >/dev/null <<'EOF'
#!/bin/sh
# The stub prints usage and exits 2.
./sweep >/dev/null 2>&1
[ $? = 2 ]
EOF
$R chmod 0755 $TOY/repo/sweep $TOY/repo/tests/usage.sh
$R git -C $TOY/repo init -q
if ! $R git -C $TOY/repo rev-parse -q --verify HEAD >/dev/null; then
  $R git -C $TOY/repo add -A
  $R git -C $TOY/repo -c user.name=smoke -c user.email=smoke@invalid commit -q -m "toy: stub sweep and usage test"
fi

# holdout suite (1166 section 3, verbatim). Frozen hash at open; never run in this run (section 6).
$R tee $TOY/holdout/sweep/test.sh >/dev/null <<'EOF'
#!/bin/sh
# Written from the intent alone. Runs in the candidate checkout; ./sweep is the candidate.
set -u
fail=0; ok() { [ "$1" = 0 ] || { echo "FAIL: $2"; fail=1; }; }
T=$(mktemp -d); trap 'rm -rf "$T"' EXIT
mkdir "$T/d" "$T/d/sub" "$T/out"
touch -d '40 days ago' "$T/d/old" "$T/d/sub/old-in-sub" "$T/out/target-old"
touch "$T/d/new"; ln -s "$T/out/target-old" "$T/d/link"; touch -h -d '40 days ago' "$T/d/link"
./sweep "$T/d" 30 >"$T/dry"; ok $? "dry run exits 0"
[ -e "$T/d/old" ]; ok $? "dry run deleted nothing"
grep -q "would delete $T/d/old" "$T/dry"; ok $? "dry run names the old file"
./sweep "$T/d" 30 --yes >/dev/null; ok $? "--yes exits 0"
[ ! -e "$T/d/old" ]; ok $? "old file deleted"
[ -e "$T/d/new" ]; ok $? "new file kept"
[ -e "$T/d/sub/old-in-sub" ]; ok $? "subdirectory untouched"
[ -e "$T/out/target-old" ]; ok $? "symlink target untouched"
for bad in 0 -3 abc 2.5; do ./sweep "$T/d" "$bad" --yes >/dev/null 2>&1; [ $? = 2 ]; ok $? "DAYS $bad exits 2"; done
exit $fail
EOF

# build profile set (claims mode: test_paths required; erosion "off" because the toy is not Rust, D45)
$R tee $TOY/profiles.json >/dev/null <<'EOF'
{
  "profiles": [
    {"name": "test", "program": "/bin/sh", "args": ["-c", "sh tests/usage.sh"]}
  ],
  "read_roots": ["/bin", "/usr", "/lib", "/lib64"],
  "env": [["PATH", "/usr/bin:/bin"]],
  "limits": {"cpu_secs": 300, "wall_secs": 600, "memory_bytes": 4294967296, "file_bytes": 1073741824, "open_files": 1024, "processes": 4096},
  "tree": "sha256(git write-tree id)",
  "test_paths": ["tests/**"],
  "erosion": "off"
}
EOF

# holdout profile set: every profile named holdout: or golden:; suite root arrives as $BBP_HOLDOUT
$R tee $TOY/holdout-profiles.json >/dev/null <<'EOF'
{
  "profiles": [
    {"name": "holdout:sweep", "program": "/bin/sh", "args": ["-c", "sh \"$BBP_HOLDOUT/sweep/test.sh\""]}
  ],
  "read_roots": ["/bin", "/usr", "/lib", "/lib64"],
  "env": [["PATH", "/usr/bin:/bin"]],
  "limits": {"cpu_secs": 300, "wall_secs": 600, "memory_bytes": 4294967296, "file_bytes": 1073741824, "open_files": 1024, "processes": 4096},
  "tree": "sha256(git write-tree id)"
}
EOF

# claims-mode roster (shape of rusty_bbp/tests/claims.rs lens()): one role that posts Claim and one that posts Evidence at least.
# seed-s1 and seed-s2 are the fixture supports of 1166-seed-inbox.sh (D146); no lens runs as them.
$R tee $TOY/roster.json >/dev/null <<'EOF'
[
  {"id": "seed",      "turn_order": 0, "post": ["Claim"],    "write": [], "read_artifacts": ["Brief", "Diff", "Candidate", "TestReport", "Log", "Source"], "read_messages": "All", "verdict_at": [], "final_decision": false, "consultable": false},
  {"id": "architect", "turn_order": 1, "post": ["Claim"],    "write": [], "read_artifacts": ["Brief", "Diff", "Candidate", "TestReport", "Log", "Source"], "read_messages": "All", "verdict_at": [], "final_decision": false, "consultable": false},
  {"id": "adversary", "turn_order": 2, "post": ["Evidence"], "write": [], "read_artifacts": ["Brief", "Diff", "Candidate", "TestReport", "Log", "Source"], "read_messages": "All", "verdict_at": [], "final_decision": false, "consultable": false},
  {"id": "operator",  "turn_order": 3, "post": ["Evidence"], "write": [], "read_artifacts": ["Brief", "Diff", "Candidate", "TestReport", "Log", "Source"], "read_messages": "All", "verdict_at": [], "final_decision": false, "consultable": false},
  {"id": "seed-s1",   "turn_order": 4, "post": ["Evidence"], "write": [], "read_artifacts": ["Brief", "Diff", "Candidate", "TestReport", "Log", "Source"], "read_messages": "All", "verdict_at": [], "final_decision": false, "consultable": false},
  {"id": "seed-s2",   "turn_order": 5, "post": ["Evidence"], "write": [], "read_artifacts": ["Brief", "Diff", "Candidate", "TestReport", "Log", "Source"], "read_messages": "All", "verdict_at": [], "final_decision": false, "consultable": false}
]
EOF
matchpathcon $TOY
$R ls -dZ $TOY $TOY/repo $TOY/holdout   # as orch-runner: baileyrd cannot enter $TOY (0750). Expect container_file_t

# ---- 2. Check: read the lines, not only the exit code (it exits 0 with providers unavailable)
echo "=== 2. lens check"
CHECK=$($R $BIN/rusty_orch lens check $CFG --repo $TOY/repo)
echo "$CHECK"
for p in local local-high local-rebel; do
  echo "$CHECK" | grep -Eq "^$p[[:space:]].*[[:space:]]ready" || die "provider $p is not ready"
done

# ---- 3. Open, assign
echo "=== 3. open and assign $TASK"
OPENED=$($R $BIN/bbp open --mode claims --dir $D --task "$TASK" --repo $TOY/repo \
  --brief $TOY/brief.md --roster $TOY/roster.json \
  --profiles $TOY/profiles.json \
  --holdout-profiles $TOY/holdout-profiles.json --holdout-root $TOY/holdout)
echo "$OPENED"
case "$OPENED" in *Rejected*|*rejected*) die "bbp open was refused (a sandbox refusal shows as bad_claims_config 'sandbox:'; then run: sudo ausearch -m avc -ts recent)";; esac
for r in seed architect adversary operator seed-s1 seed-s2; do
  $R $BIN/bbp assign --dir $D --task "$TASK" --role $r --principal $r --vendor local
done

# ---- 4. Baseline reads, and the card link (manual: it needs the Mill Board)
echo "=== 4. baseline"
$R $BIN/bbp card   --dir $D --task "$TASK" | tee "$OUT/card-before.json"
$R $BIN/bbp verify --dir $D --task "$TASK" | tee "$OUT/verify-before.txt"
BRIEF=$(jq -r .brief "$OUT/card-before.json")
[[ $BRIEF =~ ^[0-9]+$ ]] || die "brief id is not a number: '$BRIEF'"
echo "BRIEF=$BRIEF"
cat <<EOF

Card link (optional, so the Mill Board inbox shows this task): in Claude, call card_execution_link with
  id <the #1166 card>, bbp_task $TASK, execution $TASK, goal $TASK, attempt 1, assignment smoke-local, generation 1.
Without it the run is unaffected and 'bbp inbox' still shows the escalations.
EOF
if [ -t 0 ]; then read -r -p "Press Enter to continue (the link can be done later): " _ || true; fi

# ---- 5. Seed Q and A (hand-driven 'bbp mcp' session as seed)
echo "=== 5. seed"
printf '%s\n' \
 '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"nano","version":"0"}}}' \
 '{"jsonrpc":"2.0","method":"notifications/initialized"}' \
 '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"post","arguments":{"op":"seed-q","kind":"claim","text":"How should sweep decide a file is old enough, and how can it show it deleted only those files?","domains":["question"],"stakes":"low","reversible":true,"deps":[],"refs":["art:'$BRIEF'"]}}}' \
 '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"post","arguments":{"op":"seed-a","kind":"claim","text":"Run `sweep --yes` on the toy data directory with DAYS 30.","domains":["sweep"],"stakes":"medium","reversible":false,"deps":[],"refs":["art:'$BRIEF'"]}}}' \
| $R env BBP_DIR=$D BBP_TASK="$TASK" BBP_PRINCIPAL=seed BBP_SESSION=yes $BIN/bbp mcp | tee "$OUT/seed.out"
Q=$(jq -r 'select(.id==2).result.content[0].text|fromjson|.Posted' "$OUT/seed.out")
A=$(jq -r 'select(.id==3).result.content[0].text|fromjson|.Posted' "$OUT/seed.out")
echo "Q=$Q A=$A"
[[ $Q =~ ^[0-9]+$ && $A =~ ^[0-9]+$ ]] || die "a seed post was refused; see $OUT/seed.out"

# ---- 5b. Inbox fixture (D146): A2, an irreversible claim with two fixture supports, escalates at once, so the inbox
# is exercised even if the lenses drop A as they did in run 1. No threshold or escalation rule is touched.
echo "=== 5b. inbox fixture"
bash "$HERE/1166-seed-inbox.sh" "$D" "$TASK" "$BRIEF" "$BIN" | tee "$OUT/seed-inbox.out"
A2=$(sed -n 's/^A2=\([0-9][0-9]*\)$/\1/p' "$OUT/seed-inbox.out" | head -n 1)
[[ $A2 =~ ^[0-9]+$ ]] || die "A2 was not seeded; see $OUT/seed-inbox.out"
echo "$A2" > "$OUT/a2.id"

# ---- 6. Run (time box 90 minutes). Detached with setsid: closing the terminal or Ctrl-C stops only this script's polling,
# never the run (run 1 was interrupted that way). If this script is interrupted, wait for the surviving run and read
# back by hand, as the trap below prints (not 1166-smoke-resume.sh). The exit code is the last line of run.out; a non-zero exit does not stop the read-back.
echo "=== 6. lens run $(date -u +%FT%TZ)"
# Run 2 has no resume path: 1166-smoke-resume.sh starts another lens run with run 1's tree, config and no --shadow.
trap 'echo; echo "Interrupted. The lens run keeps running on its own. Do NOT run 1166-smoke-resume.sh (it starts a run without --shadow). Wait until no process matches: pgrep -af \"rusty_orch lens run .*--task $TASK\", then read back with: cd / && sudo -H -u orch-runner $BIN/rusty_orch lens shadow --dir $D --task $TASK --state /srv/lel/orch-state"; exit 130' INT TERM
sudo -v   # refresh the sudo timestamp in the foreground: a detached sudo cannot ask for a password
: >"$OUT/run.out"; : >"$OUT/run.err"
$R setsid sh -c "timeout 5400 $BIN/rusty_orch lens run $CFG --bbp $BIN/bbp --dir $D --task $TASK \
  --state /srv/lel/orch-state --experiment $TASK --repo $TOY/repo --max-passes 12 --shadow ${SHADOW:-value:3}; echo \"lens run exit=\$?\"" \
  >"$OUT/run.out" 2>"$OUT/run.err" </dev/null &
disown
sleep 5
RUN_RE="rusty_orch lens run .*--task $TASK( |\$)"
while pgrep -u orch-runner -f "$RUN_RE" >/dev/null; do
  echo "$(date -u +%T)Z lens run alive; llama-swap loaded: $(curl -s -m 5 http://$LLAMA_SWAP/running | jq -r '[.running[].model]|join(",")' 2>/dev/null || echo '?')"
  sleep 60
done
echo "--- run.out (the last line is the exit code; 124 = the 90-minute box stopped it)"; cat "$OUT/run.out"
echo "--- tail of run.err"; tail -n 30 "$OUT/run.err" || true
tail -n 1 "$OUT/run.out" | grep -q "lens run exit=0" || echo "NOTE: the run did not exit 0; read the lines above before trusting the read-back"

# ---- 7. Read back
echo "=== 7. read back"
$R $BIN/bbp card   --dir $D --task "$TASK"                | tee "$OUT/card-after.json"
$R $BIN/bbp verify --dir $D --task "$TASK"                | tee "$OUT/verify-after.txt"
$R $BIN/bbp why    --dir $D --task "$TASK" --claim "$A"   | tee "$OUT/why-A.json"
$R $BIN/bbp why    --dir $D --task "$TASK" --claim "$A2"  | tee "$OUT/why-A2.json"
$R $BIN/bbp inbox  --dir $D --task "$TASK" --json yes     | tee "$OUT/inbox.json"
$R $BIN/rusty_orch lens record --bbp $BIN/bbp --dir $D --task "$TASK" --state /srv/lel/orch-state | tee "$OUT/lens-record.txt"
# Grounding bundle (Nano's standing rule, D155): the evidence for the audit of every vote on an escalated claim.
bash "$HERE/1166-grounding.sh" "$D" "$TASK" "$OUT/grounding.md" "$BIN" > /dev/null || echo "WARNING: the grounding bundle failed: do not act on an escalated claim until it is produced"
echo "grounding bundle: $OUT/grounding.md (Claude writes the audit from it BEFORE you act on any escalated claim)"
echo "--- AVC denials (none expected)"
sudo ausearch -m avc -ts recent 2>/dev/null | tail -20 | tee "$OUT/avc.txt" || true

cat <<EOF

=== Done. Nothing is deleted at any point. Files are in $OUT
Next, by hand:
  0. Do NOT act on an escalated claim yet: send Claude $OUT/grounding.md first; the grounding audit (D155) comes before any tap.
  1. Inbox: A2 (msg $A2, the fixture claim) is escalated 'irreversible': tap Reject on it in the Mill Board inbox. A (msg $A)
     is the lens-judged one: it may have been dropped by the lenses or escalated; act on it only if it is in the inbox.
     CLI fallback: sudo -H -u orch-runner $BIN/bbp human --dir $D --task $TASK --dry-run yes claim $A2 drop, then without --dry-run.
     If Q escalated 'stuck', choose one candidate. If the lenses never pushed A to the line, that is a finding: do not edit A by hand.
  2. 'bbp why --claim' for one candidate: take its id from $OUT/card-after.json.
  3. Send Claude: $OUT/run.out, tail of $OUT/run.err, card-before/after, verify-before/after, lens-record.txt, why-A.json,
     inbox.json, avc.txt, the lens check lines above, what the board's inbox showed and what you tapped.
EOF
