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
# calibration tree, D246), LEL_HOST (default baileyai), LEL_PROFILE (a lel-drive-stats/2 file; default
# profile otherwise).
set -euo pipefail
unset CDPATH

die() { echo "STOP: $*" >&2; exit 1; }

DATA=${1:-}
[ -n "$DATA" ] || die "usage: $0 DATA_DIR (a directory on the data disk)"
[ -d "$DATA" ] || die "$DATA is not an existing directory"
DATA=$(realpath -e "$DATA")
SEED=${LEL_SEED:-1319}
SCALES=${LEL_SCALES:-0.1 1.0}
[[ $SEED =~ ^[0-9]+$ ]] || die "LEL_SEED must be a whole number"
for s in $SCALES; do [[ $s =~ ^[0-9]+(\.[0-9]+)?$ ]] || die "scale $s is not a number"; done

REPO_ROOT=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
SHA=$(git -C "$REPO_ROOT" rev-parse --short=12 HEAD)
HOME_DIR=$HOME/lel-1319
MANIFESTS=$HOME_DIR/manifests
TREES=$DATA/lel-1319
REPORT=$HOME_DIR/report-$(date -u +%Y%m%dT%H%M%SZ).txt
BIN=$REPO_ROOT/target/release/lel-treegen

# ---- 0. Pre-flight: read-only
echo "=== 0. pre-flight $(date -u +%FT%TZ), commit $SHA, seed $SEED, scales $SCALES"
[ "$(id -u)" != 0 ] || die "run as your user, not root"
[ "$(hostname -s | tr '[:upper:]' '[:lower:]')" = "${LEL_HOST:-baileyai}" ] || die "not on BaileyAi (set LEL_HOST if its short name differs)"
for c in git cargo findmnt lsblk lscpu df free nproc awk sync realpath; do command -v "$c" >/dev/null || die "$c is not on PATH"; done
[ -z "$(git -C "$REPO_ROOT" status --porcelain)" ] || die "the checkout has local changes"
git -C "$REPO_ROOT" fetch -q origin main
git -C "$REPO_ROOT" merge-base --is-ancestor HEAD origin/main || die "HEAD $SHA is not on origin/main: run merged code only"
[ -f "$REPO_ROOT/crates/tools/lel_treegen/src/fsio.rs" ] || die "lel_treegen slice 2 (write, verify) is not merged at $SHA"
case "$HOME_DIR/" in "$DATA"/*) die "the data dir contains ~/lel-1319: manifests must stay outside the trees";; esac
case "$DATA/" in "$HOME_DIR"/*) die "the data dir is inside ~/lel-1319";; esac
PROFILE_ARGS=()
if [ -n "${LEL_PROFILE:-}" ]; then
  [ -f "$LEL_PROFILE" ] || die "LEL_PROFILE $LEL_PROFILE is not a file"
  PROFILE_ARGS=(--profile "$LEL_PROFILE")
fi

# Space: tree + delta + 10% headroom per scale, against free space on the data disk.
need=0
for s in $SCALES; do
  [ ! -e "$TREES/seed$SEED-scale$s" ] || die "$TREES/seed$SEED-scale$s exists: move it or pick another seed"
  [ ! -e "$MANIFESTS/seed$SEED-scale$s" ] || die "$MANIFESTS/seed$SEED-scale$s exists: move it or pick another seed"
  need=$(awk -v n="$need" -v s="$s" 'BEGIN { printf "%.0f", n + s * 560e9 }')
done
free=$(df -B1 --output=avail "$DATA" | tail -1 | tr -d ' ')
[ "$free" -ge "$need" ] || die "$DATA has $free bytes free; scales $SCALES need about $need"

# ---- 1. Build
echo "=== 1. build lel-treegen at $SHA"
(cd "$REPO_ROOT" && cargo build --release --locked -p lel_treegen)

# ---- 2. Hardware facts (aggregates only, D243)
echo "=== 2. hardware facts"
mkdir -p "$MANIFESTS"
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
  echo "profile: ${LEL_PROFILE:+stats file}${LEL_PROFILE:-default}"
} | tee "$REPORT"

# ---- 3. Plan, write and verify each scale
for s in $SCALES; do
  name=seed$SEED-scale$s
  m=$MANIFESTS/$name
  t=$TREES/$name
  echo "=== 3. $name"
  mkdir -p "$TREES"
  plan_out=$("$BIN" plan --seed "$SEED" --scale "$s" "${PROFILE_ARGS[@]}" --manifest "$m")
  echo "$plan_out"
  t0=$(date +%s)
  "$BIN" write --manifest "$m" --out "$t"
  sync -f "$t"
  t1=$(date +%s)
  "$BIN" verify --manifest "$m" --out "$t"
  t2=$(date +%s)
  {
    echo "[$name]"
    echo "plan: $plan_out"
    echo "manifest_sha256: $(cut -d' ' -f1 "$m/manifest.sha256")"
    echo "write_seconds: $((t1 - t0))"
    echo "verify_seconds: $((t2 - t1)) (page cache warm, information only)"
  } | tee -a "$REPORT"
done
echo "data_free_bytes_after: $(df -B1 --output=avail "$DATA" | tail -1 | tr -d ' ')" | tee -a "$REPORT"

echo "=== done. Send Claude $REPORT (aggregates only: no file names or contents from your disks)."
echo "    The delta is NOT applied: the protocol applies it after a complete first scan (section 5)."
