#!/bin/bash
# #1319 slice 3: generate the synthetic dedup test tree on BaileyAi and record the reference facts.
# Design and protocol: 1319-synthetic-tree-design.md (D240-D243, D246). Prompt: 1319-generate-tree.md.
#
# Run from a clean checkout of merged main, as baileyrd (not root), inside tmux:
#   tmux new -s tree 'bash docs/projects/let-em-loose/1319-generate-tree.sh /path/on/data/disk; exec bash'
#
# The tree for each scale goes to DATA/lel-1319/seed<S>-scale<F>; its manifest (the answer key) goes to
# ~/lel-1319/manifests/seed<S>-scale<F>, which must stay outside every tree and every sandbox mount.
# Nothing existing is overwritten or deleted: every directory it writes must not exist yet.
# The report (~/lel-1319/report-<UTC>.txt) holds hardware facts, digests, counts and timings only (D243).
#
# Environment: LEL_SEED (default 1319), LEL_SCALES (default "0.1 1.0": the 1/10 slice and the one full
# calibration tree, D246; only 0.1 and 1.0, each at most once), LEL_HOST (default baileyai), LEL_PROFILE
# (a lel-drive-stats/2 file; default profile otherwise), LEL_CHECK_ONLY=1 (run the pre-flight and stop).
#
# Step 0 is read-only: it creates, fetches and changes nothing, so pull before running (the runbook does).
set -euo pipefail
unset CDPATH

die() { echo "STOP: $*" >&2; exit 1; }
# A path the run will create or use as a parent: a real directory or nothing, never a link.
dir_or_absent() {
  [ ! -L "$1" ] || die "$1 is a symbolic link"
  [ ! -e "$1" ] || [ -d "$1" ] || die "$1 exists and is not a directory"
}
# A path the run will create: nothing may be there, not even a dangling link.
absent() { [ ! -e "$1" ] && [ ! -L "$1" ] || die "$1 exists: move it or pick another seed"; }

# ---- 0. Pre-flight: read-only
DATA=${1:-}
[ -n "$DATA" ] || die "usage: $0 DATA_DIR (a directory on the data disk)"
[ -d "$DATA" ] || die "$DATA is not an existing directory"
DATA=$(realpath -e "$DATA")
SEED=${LEL_SEED:-1319}
[[ $SEED =~ ^[0-9]+$ ]] || die "LEL_SEED must be a whole number"
read -ra SCALES <<<"${LEL_SCALES:-0.1 1.0}"
[ "${#SCALES[@]}" -gt 0 ] || die "LEL_SCALES names no scale"
seen=" "
for s in "${SCALES[@]}"; do
  case $s in 0.1 | 1.0) ;; *) die "scale $s is not allowed: D246 calls for the 0.1 slice and one 1.0 calibration tree";; esac
  case $seen in *" $s "*) die "scale $s is repeated";; esac
  seen="$seen$s "
done
[ "$(id -u)" != 0 ] || die "run as your user, not root"
[ "$(hostname -s | tr '[:upper:]' '[:lower:]')" = "${LEL_HOST:-baileyai}" ] || die "not on BaileyAi (set LEL_HOST if its short name differs)"

REPO_ROOT=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
SHA=$(git -C "$REPO_ROOT" rev-parse --short=12 HEAD)
HOME_DIR=$HOME/lel-1319
MANIFESTS=$HOME_DIR/manifests
TREES=$DATA/lel-1319
REPORT=$HOME_DIR/report-$(date -u +%Y%m%dT%H%M%SZ).txt
BIN=$REPO_ROOT/target/release/lel-treegen
echo "=== 0. pre-flight $(date -u +%FT%TZ), commit $SHA, seed $SEED, scales ${SCALES[*]}"

case "$HOME_DIR/" in "$DATA"/*) die "the data dir contains ~/lel-1319: manifests must stay outside the trees";; esac
case "$DATA/" in "$HOME_DIR"/*) die "the data dir is inside ~/lel-1319";; esac
for d in "$HOME_DIR" "$MANIFESTS" "$TREES"; do dir_or_absent "$d"; done
absent "$REPORT"
for s in "${SCALES[@]}"; do
  absent "$TREES/seed$SEED-scale$s"
  absent "$MANIFESTS/seed$SEED-scale$s"
done
PROFILE_ARGS=()
if [ -n "${LEL_PROFILE:-}" ]; then
  [ -f "$LEL_PROFILE" ] || die "LEL_PROFILE $LEL_PROFILE is not a file"
  PROFILE_ARGS=(--profile "$LEL_PROFILE")
fi

for c in git cargo findmnt lsblk lscpu df free nproc awk sync realpath; do command -v "$c" >/dev/null || die "$c is not on PATH"; done
[ -z "$(git -C "$REPO_ROOT" status --porcelain)" ] || die "the checkout has local changes"
git -C "$REPO_ROOT" rev-parse -q --verify origin/main >/dev/null || die "no origin/main: pull main first"
git -C "$REPO_ROOT" merge-base --is-ancestor HEAD origin/main || die "HEAD $SHA is not on origin/main: run merged code only"
[ -f "$REPO_ROOT/crates/tools/lel_treegen/src/fsio.rs" ] || die "lel_treegen slice 2 (write, verify) is not merged at $SHA"

# Space: tree + delta + 10% headroom per scale (1.1 x 560 GB at most), against free space on the data disk.
need=0
for s in "${SCALES[@]}"; do need=$(awk -v n="$need" -v s="$s" 'BEGIN { printf "%.0f", n + s * 560e9 }'); done
free=$(df -B1 --output=avail "$DATA" | tail -1 | tr -d ' ')
[ "$free" -ge "$need" ] || die "$DATA has $free bytes free; scales ${SCALES[*]} need about $need"
if [ "${LEL_CHECK_ONLY:-0}" = 1 ]; then echo "=== pre-flight passed; nothing was written"; exit 0; fi

# ---- 1. Build
echo "=== 1. build lel-treegen at $SHA"
# --target-dir pins the output to BIN, whatever CARGO_TARGET_DIR or a Cargo config says.
(cd "$REPO_ROOT" && cargo build --release --locked --target-dir "$REPO_ROOT/target" -p lel_treegen)

# ---- 2. Reserve the outputs, then record hardware facts (aggregates only, D243)
# Each directory is created by a plain mkdir (no -p) and the report with noclobber (O_EXCL), so an
# entry or link that appeared since the pre-flight stops the run instead of being followed.
echo "=== 2. hardware facts"
for d in "$HOME_DIR" "$MANIFESTS" "$TREES"; do
  dir_or_absent "$d"
  [ -d "$d" ] || mkdir -- "$d" || die "could not create $d"
done
(set -o noclobber && : >"$REPORT") || die "$REPORT appeared since the pre-flight"
src=$(findmnt -no SOURCE -T "$DATA")
disk=$(lsblk -no PKNAME "$src" 2>/dev/null | head -1)
{
  echo "lel-1319 generation report"
  echo "date_utc: $(date -u +%FT%TZ)"
  echo "commit: $SHA"
  echo "host: $(hostname -s)"
  echo "kernel: $(uname -r)"
  echo "os: $(. /etc/os-release && echo "$PRETTY_NAME")"
  echo "cpu: $(lscpu | sed -n 's/^Model name: *//p' | head -1)"
  echo "cpu_threads: $(nproc)"
  echo "ram_bytes: $(free -b | awk '/^Mem:/ { print $2 }')"
  echo "data_mount: $(findmnt -no TARGET -T "$DATA")"
  echo "data_fstype: $(findmnt -no FSTYPE -T "$DATA")"
  echo "data_mount_options: $(findmnt -no OPTIONS -T "$DATA")"
  echo "data_disk: $(lsblk -dno MODEL,SIZE,ROTA,TRAN "/dev/${disk:-${src#/dev/}}" 2>/dev/null | tr -s ' ' || echo unknown)"
  echo "data_free_bytes_before: $free"
  echo "seed: $SEED"
} | tee -a "$REPORT"

# ---- 3. Plan, write and verify each scale
header_field() { head -1 "$1/manifest.jsonl" | sed -n "s/.*\"$2\":\"\([^\"]*\)\".*/\1/p"; }
for s in "${SCALES[@]}"; do
  name=seed$SEED-scale$s
  m=$MANIFESTS/$name
  t=$TREES/$name
  echo "=== 3. $name"
  t0=$(date +%s)
  plan_out=$("$BIN" plan --seed "$SEED" --scale "$s" "${PROFILE_ARGS[@]}" --manifest "$m")
  echo "$plan_out"
  t1=$(date +%s)
  "$BIN" write --manifest "$m" --out "$t"
  sync -f "$t"
  t2=$(date +%s)
  "$BIN" verify --manifest "$m" --out "$t"
  t3=$(date +%s)
  {
    echo "[$name]"
    echo "plan: $plan_out"
    echo "manifest_sha256: $(cut -d' ' -f1 "$m/manifest.sha256")"
    echo "profile_source: $(header_field "$m" profile_source)"
    echo "profile_sha256: $(header_field "$m" profile_sha256)"
    echo "plan_seconds: $((t1 - t0))"
    echo "write_seconds: $((t2 - t1))"
    echo "verify_seconds: $((t3 - t2)) (page cache warm, information only)"
  } | tee -a "$REPORT"
done
echo "data_free_bytes_after: $(df -B1 --output=avail "$DATA" | tail -1 | tr -d ' ')" | tee -a "$REPORT"

echo "=== done. Send Claude $REPORT (aggregates only: no file names or contents from your disks)."
echo "    The delta is NOT applied: the protocol applies it after a complete first scan (section 5)."
