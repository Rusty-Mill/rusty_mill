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
# calibration tree, D246; only 0.1 and 1.0, each at most once), LEL_HOST (default ai, BaileyAi's `hostname -s`), LEL_PROFILE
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
[ "$(hostname -s | tr '[:upper:]' '[:lower:]')" = "${LEL_HOST:-ai}" ] || die "not on BaileyAi (set LEL_HOST if its short name differs)"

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

# Space, nominal: the tree, the delta reserve and the margin (space_need) for 500 GB x scale. Step 3
# checks again against the bytes the plans actually hold, before any tree is written.
space_need() { awk -v b="$1" -v d="$DELTA_RESERVE" -v m="$MARGIN" 'BEGIN { printf "%.0f", b * (1 + d) * (1 + m) }'; }
free_bytes() { df -B1 --output=avail "$DATA" | tail -1 | tr -d ' '; }
DELTA_RESERVE=0.1 # the delta adds 50 GB x scale, a tenth of the tree (design section 2)
MARGIN=0.1        # filesystem overhead and plan variance
nominal=0
for s in "${SCALES[@]}"; do nominal=$(awk -v n="$nominal" -v s="$s" 'BEGIN { printf "%.0f", n + s * 500e9 }'); done
need=$(space_need "$nominal")
free=$(free_bytes)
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
# The physical disk(s) under the mount: a partition, LVM or dm-crypt source has no model of its own.
# These facts are informational: if lsblk fails or finds nothing, the report says unknown and the run goes on.
disks=$(lsblk -slnpo NAME,TYPE "$src" 2>/dev/null | awk '$2 == "disk" { print $1 }' | sort -u) || disks=""
disk_fact() { # DEVICE: model, size, rotational flag and transport, each "unknown" when lsblk can't say
  local pairs key value out=""
  pairs=$(lsblk -dnPo MODEL,SIZE,ROTA,TRAN "$1" 2>/dev/null) || pairs=""
  for key in MODEL SIZE ROTA TRAN; do
    value=$(sed -n "s/.*$key=\"\([^\"]*\)\".*/\1/p" <<<"$pairs" | sed 's/ *$//')
    out+="${out:+ }${key,,}=${value:-unknown}"
  done
  echo "$out"
}
disk_facts() { local d out=""; for d in ${disks:-$src}; do out+="${out:+; }$(disk_fact "$d")"; done; echo "$out"; }
# The mount path stays on this terminal. The report names the mount by its role, and keeps only mount
# options that change I/O behaviour: raw options can carry hosts, addresses or user names.
echo "data mount (shown here only, not in the report): $(findmnt -no TARGET -T "$DATA")"
io_options() { tr ',' '\n' | grep -E '^(noatime|relatime|strictatime|lazytime|nodiratime|discard|ssd|nobarrier|sync|async|compress(-force)?=[a-z0-9:]+)$' | paste -sd, -; }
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
  echo "data_mount: the data disk"
  echo "data_fstype: $(findmnt -no FSTYPE -T "$DATA")"
  echo "data_mount_io_options: $(findmnt -no OPTIONS -T "$DATA" | io_options)"
  echo "data_disk: $(disk_facts)"
  echo "data_free_bytes_before: $free"
  echo "seed: $SEED"
} | tee -a "$REPORT"

# ---- 3. Plan every scale, then check space against the plans' actual bytes
header_field() { head -1 "$1/manifest.jsonl" | sed -n "s/.*\"$2\":\"\([^\"]*\)\".*/\1/p"; }
header_number() { head -1 "$1/manifest.jsonl" | sed -n "s/.*\"$2\":\([0-9][0-9]*\).*/\1/p"; }
declare -A PLAN_OUT PLAN_SECONDS
planned=0
for s in "${SCALES[@]}"; do
  m=$MANIFESTS/seed$SEED-scale$s
  echo "=== 3. plan seed$SEED-scale$s"
  t0=$(date +%s)
  PLAN_OUT[$s]=$("$BIN" plan --seed "$SEED" --scale "$s" "${PROFILE_ARGS[@]}" --manifest "$m")
  PLAN_SECONDS[$s]=$(($(date +%s) - t0))
  echo "${PLAN_OUT[$s]}"
  b=$(header_number "$m" bytes)
  [ -n "$b" ] || die "$m/manifest.jsonl has no byte count in its header"
  planned=$((planned + b))
done
need=$(space_need "$planned")
free=$(free_bytes)
echo "planned_bytes: $planned, need_with_delta_and_margin: $need, data_free_bytes: $free" | tee -a "$REPORT"
[ "$free" -ge "$need" ] || die "the plans hold $planned bytes and need $need with the delta reserve and margin, but $DATA has $free free. No tree was written; the manifests in $MANIFESTS are plans only, so move them before a rerun"

# ---- 4. Write and verify each scale
for s in "${SCALES[@]}"; do
  name=seed$SEED-scale$s
  m=$MANIFESTS/$name
  t=$TREES/$name
  echo "=== 4. write and verify $name"
  t1=$(date +%s)
  "$BIN" write --manifest "$m" --out "$t"
  sync -f "$t"
  t2=$(date +%s)
  "$BIN" verify --manifest "$m" --out "$t"
  t3=$(date +%s)
  {
    echo "[$name]"
    echo "plan: ${PLAN_OUT[$s]}"
    echo "manifest_sha256: $(cut -d' ' -f1 "$m/manifest.sha256")"
    echo "profile_source: $(header_field "$m" profile_source)"
    echo "profile_sha256: $(header_field "$m" profile_sha256)"
    echo "plan_seconds: ${PLAN_SECONDS[$s]}"
    echo "write_seconds: $((t2 - t1))"
    echo "verify_seconds: $((t3 - t2)) (page cache warm, information only)"
  } | tee -a "$REPORT"
done
echo "data_free_bytes_after: $(free_bytes)" | tee -a "$REPORT"

echo "=== done. Send Claude $REPORT (aggregates only: no file names or contents from your disks)."
echo "    The delta is NOT applied: the protocol applies it after a complete first scan (section 5)."
