#!/bin/bash
# #1236 slice 3: dry freeze of the dedup stage-1 holdout suite on BaileyAi (D262). No model call, $0.
#   bash dry-freeze.sh
# Run as baileyrd from any directory; it asks for sudo once. It opens a throwaway claims task in a
# scratch BBP dir with the staged suite as its holdout, prints the holdout digest, then stores a dry
# candidate that adds tests/frozen/x, golden/y and src/dry.txt and checks it is refused
# protected_path naming the first two only. Nothing touches /srv/lel/bbp.
# D261: no step prints a test body; the suite is handled by path, size and sha256 only.
# The holdout root is the four .py files plus golden/; golden is listed by file count and one tree hash.
set -euo pipefail

TASK=dedup-1236-dry
ROOT=/srv/lel/dry-1236            # scratch: bbp/ is the BBP dir, cfg/ the open inputs; delete when done
D=$ROOT/bbp
CFG=$ROOT/cfg
REPO=/srv/lel/dedup-manager
BASE=8dcac919ee2a97f04f60355561da1d395bcb7cf5
HOLDOUT=/srv/lel/dedup-manager-holdout   # same absolute root as the real open: the digest covers it
HPROFILES=/srv/lel/dedup-manager-holdout.profiles.json
BIN=/opt/lel/current/bin
R="sudo -H -u orch-runner"
# HERE-BEGIN (before cd /: the script's real directory, symlinks resolved; the test extracts these lines)
SELF=$(readlink -f -- "$0") && [[ $SELF == /* && -f $SELF ]] || { echo "STOP: cannot resolve this script's real path from $0" >&2; exit 1; }
HERE=${SELF%/*}
[ -f "$HERE/golden-digest.sh" ] || { echo "STOP: golden-digest.sh not found next to $SELF" >&2; exit 1; }
# HERE-END
cd /   # orch-runner cannot enter baileyrd's directories

die() { echo "STOP: $*" >&2; exit 1; }
mcp() { $R env BBP_DIR=$D BBP_TASK=$TASK BBP_PRINCIPAL=dry BBP_SESSION=yes $BIN/bbp mcp; }
init='{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"nano","version":"0"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}'
call() { # tool, arguments JSON: one tools/call as id 2
  jq -nc --arg t "$1" --argjson a "$2" '{jsonrpc:"2.0",id:2,method:"tools/call",params:{name:$t,arguments:$a}}'
}
result() { jq -c 'select(.id==2).result'; }

# ---- 0. Pre-flight
echo "=== 0. pre-flight $(date -u +%FT%TZ)"
command -v jq >/dev/null || die "jq is not installed"
$R test -x $BIN/bbp || die "$BIN/bbp missing"
echo "bbp: $(readlink -f /opt/lel/current)"
[ "$($R git -C $REPO rev-parse HEAD)" = $BASE ] || die "$REPO HEAD is not $BASE"
$R test -r $HPROFILES || die "$HPROFILES missing"
sudo test -e $ROOT && die "$ROOT exists: a dry run was already done here; remove it (sudo rm -rf $ROOT) to redo"
echo "suite (path, size, sha256):"
for f in match image safety resume; do
  printf '%s %s %s\n' $f.py "$($R stat -c %s $HOLDOUT/$f.py)" "$($R sha256sum $HOLDOUT/$f.py | cut -d' ' -f1)"
done
# The root is the four files plus golden/ (the signed-off golden set, staged 2026-12-13); the digest covers both.
[ "$($R find $HOLDOUT -mindepth 1 -maxdepth 1 -printf '%f\n' | sort | tr '\n' ' ')" = "golden image.py match.py resume.py safety.py " ] \
  || die "$HOLDOUT holds something besides the four files and golden/"
echo "golden (file count, tree sha256):"
$R bash -s -- $HOLDOUT/golden <"$HERE/golden-digest.sh" || die "golden digest failed"

# ---- 1. Stage the open inputs (scratch; container_file_t is the policy default)
echo "=== 1. stage $ROOT"
sudo install -d -o orch-runner -g orch-runner -m 0750 $ROOT $D $CFG
$R git -C $REPO show $BASE:INTENT.md | $R tee $CFG/brief.md >/dev/null
$R tee $CFG/roster.json >/dev/null <<'EOF'
[
  {"id": "dry", "turn_order": 0, "post": ["Claim", "Evidence"], "write": ["Diff", "Candidate", "Source"], "read_artifacts": ["Brief", "Diff", "Candidate", "TestReport", "Log", "Source"], "read_messages": "All", "verdict_at": [], "final_decision": false, "consultable": false}
]
EOF
# Build set: a placeholder test profile (never run here); what matters is protected + baseline.
$R tee $CFG/profiles.json >/dev/null <<EOF
{
  "profiles": [
    {"name": "test", "program": "/bin/sh", "args": ["-c", "exec seam/run test"]}
  ],
  "read_roots": ["/bin", "/usr", "/lib", "/lib64"],
  "env": [["PATH", "/usr/bin:/bin"]],
  "limits": {"cpu_secs": 900, "wall_secs": 900, "memory_bytes": 4294967296, "file_bytes": 268435456, "open_files": 256, "processes": 4096},
  "tree": "sha256(git write-tree id)",
  "test_paths": ["tests/**", "golden/**"],
  "protected": ["tests/frozen/**", "golden/**"],
  "baseline": "$BASE",
  "erosion": "off"
}
EOF

# ---- 2. Open with the holdout suite
echo "=== 2. open $TASK"
OPENED=$($R $BIN/bbp open --mode claims --dir $D --task $TASK --repo $REPO \
  --brief $CFG/brief.md --roster $CFG/roster.json --profiles $CFG/profiles.json \
  --holdout-profiles $HPROFILES --holdout-root $HOLDOUT)
echo "$OPENED"
case "$OPENED" in *Rejected*|*rejected*) die "bbp open was refused (sandbox: sudo ausearch -m avc -ts recent)";; esac
$R $BIN/bbp assign --dir $D --task $TASK --role dry --principal dry --vendor local
DIGEST=$($R sh -c "ls $D/profiles/*.holdout/" | sed -n 's/\.json$//p')
[ "$(printf '%s\n' "$DIGEST" | wc -l)" = 1 ] && [ -n "$DIGEST" ] || die "expected one holdout set, got: $DIGEST"
echo "HOLDOUT_DIGEST=$DIGEST"
BRIEF=$($R $BIN/bbp card --dir $D --task $TASK | jq -r .brief)
[[ $BRIEF =~ ^[0-9]+$ ]] || die "brief id is not a number: '$BRIEF'"

# ---- 3. Dry candidate: a claim, a diff touching two protected paths and one free path, the candidate
echo "=== 3. dry candidate"
CLAIM=$(printf '%s\n%s\n' "$init" "$(call post '{"op":"dry-claim","kind":"claim","text":"Dry run: check protected paths.","domains":["dedup"],"stakes":"low","reversible":true,"deps":[],"refs":["art:'"$BRIEF"'"]}')" \
  | mcp | result | jq -r '.content[0].text|fromjson|.Posted')
[[ $CLAIM =~ ^[0-9]+$ ]] || die "the claim was refused"
PATCH=$(cat <<'EOF'
diff --git a/tests/frozen/x b/tests/frozen/x
new file mode 100644
--- /dev/null
+++ b/tests/frozen/x
@@ -0,0 +1 @@
+x
diff --git a/golden/y b/golden/y
new file mode 100644
--- /dev/null
+++ b/golden/y
@@ -0,0 +1 @@
+y
diff --git a/src/dry.txt b/src/dry.txt
new file mode 100644
--- /dev/null
+++ b/src/dry.txt
@@ -0,0 +1 @@
+dry
EOF
)
DIFF=$(printf '%s\n%s\n' "$init" "$(call put_artifact "$(jq -nc --arg b "$PATCH"$'\n' '{op:"dry-diff",kind:"diff",body:$b}')")" \
  | mcp | result | jq -r '.content[0].text|fromjson|.Stored')
[[ $DIFF =~ ^[0-9]+$ ]] || die "the diff was refused"
OUT=$(printf '%s\n%s\n' "$init" "$(call put_artifact '{"op":"dry-cand","kind":"candidate","base":"'$BASE'","diffs":['"$DIFF"'],"claim":'"$CLAIM"'}')" \
  | mcp | result)
echo "candidate: $OUT"

# ---- 4. Verdict
fail=0
check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fail=1; fi; }
TEXT=$(jq -r '.content[0].text' <<<"$OUT")
check "refused" '[ "$(jq -r .isError <<<"$OUT")" = true ]'
check "code protected_path" 'grep -q ProtectedPath <<<"$TEXT"'
check "names tests/frozen/x" 'grep -q tests/frozen/x <<<"$TEXT"'
check "names golden/y" 'grep -q golden/y <<<"$TEXT"'
check "does not name src/dry.txt" '! grep -q src/dry.txt <<<"$TEXT"'
$R $BIN/bbp verify --dir $D --task $TASK
echo "HOLDOUT_DIGEST=$DIGEST"
[ $fail = 0 ] && echo "DRY FREEZE OK" || echo "DRY FREEZE FAILED"
exit $fail
