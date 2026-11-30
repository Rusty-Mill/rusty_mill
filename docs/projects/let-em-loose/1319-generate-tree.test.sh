#!/bin/bash
# Offline refusal checks for 1319-generate-tree.sh: no build, no generation, no host, no network.
# Most cases stop in the read-only pre-flight; two run past it on stubs to the actual-plan space check.
#   bash docs/projects/let-em-loose/1319-generate-tree.test.sh
set -uo pipefail
GEN=$(cd "$(dirname "$0")" && pwd)/1319-generate-tree.sh
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
HOST=$(hostname -s | tr '[:upper:]' '[:lower:]')
bad=0
fresh() { rm -rf "$W/home" "$W/data"; mkdir "$W/home" "$W/data"; }
run() { HOME=$W/home LEL_HOST=${HOST_OVERRIDE:-$HOST} LEL_CHECK_ONLY=1 bash "$GEN" "$@" 2>&1; }
case_() { # NAME WANT_SUBSTRING ARGS...
  local name=$1 want=$2; shift 2
  out=$(run "$@"); got=$?
  if [ "$got" = 1 ] && [[ $out == *"STOP: "*"$want"* ]]; then echo "ok   $name"
  else echo "FAIL $name: exit $got, want STOP containing '$want'"; sed 's/^/       /' <<<"$out"; bad=1; fi
}

fresh
case_ "no data dir"                     "usage"                    ""
case_ "data dir missing"                "not an existing directory" "$W/nowhere"
LEL_SEED=x case_ "seed not a number"    "whole number"             "$W/data"
LEL_SCALES=2.0 case_ "scale beyond calibration" "not allowed"      "$W/data"
LEL_SCALES=0.10 case_ "scale spelled otherwise" "not allowed"      "$W/data"
LEL_SCALES="0.1 0.1" case_ "repeated scale" "repeated"             "$W/data"
LEL_SCALES="1.0 1.0" case_ "second full tree" "repeated"           "$W/data"
LEL_SCALES=" " case_ "no scale"         "names no scale"           "$W/data"

if [ "$(id -u)" = 0 ]; then
  echo "skip the remaining cases: they need a normal user (the script refuses root)"
  exit "$bad"
fi
HOST_OVERRIDE=not-this-host case_ "other host" "not on BaileyAi"   "$W/data"

# The default host (LEL_HOST unset) against a stubbed `hostname -s`. The check is an operator guard
# against running on the wrong machine, not a unique host identity. A planted tree makes a passing
# host check visible: the run goes on to stop at "exists".
HB=$W/hostbin; mkdir -p "$HB"
host_case() { # NAME STUB_HOSTNAME LEL_HOST(or -) WANT_SUBSTRING
  printf '#!/bin/sh\necho %s\n' "$2" >"$HB/hostname"; chmod +x "$HB/hostname"
  fresh; mkdir -p "$W/data/lel-1319/seed1319-scale0.1"
  if [ "$3" = - ]; then out=$(env -u LEL_HOST HOME=$W/home LEL_CHECK_ONLY=1 PATH="$HB:$PATH" bash "$GEN" "$W/data" 2>&1)
  else out=$(HOME=$W/home LEL_HOST=$3 LEL_CHECK_ONLY=1 PATH="$HB:$PATH" bash "$GEN" "$W/data" 2>&1); fi
  if [[ $out == *"STOP: "*"$4"* ]]; then echo "ok   $1"; else echo "FAIL $1: want STOP containing '$4'"; sed 's/^/       /' <<<"$out"; bad=1; fi
}
host_case "default host: ai passes"                   ai       -        "seed1319-scale0.1 exists"
host_case "default host: AI passes (case-folded)"     AI       -        "seed1319-scale0.1 exists"
host_case "default host: another name stops"          otherbox -        "not on BaileyAi"
host_case "default host: the old name stops"          baileyai -        "not on BaileyAi"
host_case "explicit LEL_HOST matching passes"         otherbox otherbox "seed1319-scale0.1 exists"
host_case "explicit LEL_HOST not matching stops"      ai       otherbox "not on BaileyAi"

fresh; ln -s "$W/data" "$W/home/lel-1319"
case_ "home output dir is a link"       "symbolic link"            "$W/data"
fresh; mkdir "$W/home/lel-1319"; : >"$W/home/lel-1319/manifests"
case_ "manifest dir is a file"          "not a directory"          "$W/data"
fresh; mkdir -p "$W/data/lel-1319/seed1319-scale0.1"
case_ "tree exists"                     "seed1319-scale0.1 exists" "$W/data"
fresh; mkdir -p "$W/home/lel-1319/manifests"; ln -s "$W/nowhere" "$W/home/lel-1319/manifests/seed1319-scale1.0"
case_ "dangling link at a manifest dir" "seed1319-scale1.0 exists" "$W/data"
fresh; ln -s "$W/nowhere" "$W/data/lel-1319"
case_ "tree parent is a link"           "symbolic link"            "$W/data"
fresh
case_ "data dir holds the manifests"    "contains ~/lel-1319"      "$W"

# Past the pre-flight, with stubs only (a throwaway git repo, cargo, df and lel-treegen): the nominal
# check passes, then the plans' actual bytes decide whether any tree is written.
R=$W/repo; B=$W/bin; mkdir -p "$R/docs/projects/let-em-loose" "$R/crates/tools/lel_treegen/src" "$R/target/release" "$B"
cp "$GEN" "$R/docs/projects/let-em-loose/"; : >"$R/crates/tools/lel_treegen/src/fsio.rs"; echo target/ >"$R/.gitignore"
git -C "$R" init -q && git -C "$R" add -A && git -C "$R" -c user.name=t -c user.email=t@t commit -qm stub \
  && git -C "$R" update-ref refs/remotes/origin/main HEAD
printf '#!/bin/sh\nexit 0\n' >"$B/cargo"
printf '#!/bin/sh\necho Avail; echo "$STUB_FREE"\n' >"$B/df"
# Mocked mount metadata that must never reach the report: a private path, an address and a user name.
cat >"$B/findmnt" <<'STUB'
#!/bin/sh
case $2 in SOURCE) echo /dev/stubdisk1 ;; TARGET) echo /mnt/secret-share ;; FSTYPE) echo nfs4 ;;
  OPTIONS) echo rw,noatime,addr=10.9.8.7,username=someone,compress=zstd:3 ;; esac
STUB
# lsblk modes: an LVM root as on BaileyAi (only the physical disk at the bottom has a model), a source
# with no physical ancestor and no model, or lsblk failing outright.
cat >"$B/lsblk" <<'STUB'
#!/bin/sh
case "${STUB_LSBLK:-lvm}" in fail) exit 1 ;; none) case "$*" in *-dnPo*) echo 'MODEL="" SIZE="1T" ROTA="0" TRAN=""' ;; esac; exit 0 ;; esac
case "$*" in
  *-slnpo*) printf '/dev/mapper/vg-root lvm\n/dev/nvme0n1p3 part\n/dev/nvme0n1 disk\n' ;;
  *-dnPo*/dev/nvme0n1) echo 'MODEL="StubModel   " SIZE="1T" ROTA="0" TRAN="nvme"' ;;
  *-dnPo*) echo 'MODEL="" SIZE="1T" ROTA="0" TRAN=""' ;;
esac
STUB
cat >"$R/target/release/lel-treegen" <<'STUB'
#!/bin/bash
[ "$1" = plan ] || { : >"$STUB_MARK"; exit 1; }
while [ $# -gt 0 ]; do [ "$1" = --manifest ] && m=$2; shift; done
mkdir "$m" && echo "{\"record\":\"header\",\"profile_source\":\"default\",\"bytes\":$STUB_BYTES}" >"$m/manifest.jsonl"
echo "x  manifest.jsonl" >"$m/manifest.sha256"; echo "stub plan, $STUB_BYTES bytes"
STUB
chmod +x "$B/cargo" "$B/df" "$B/findmnt" "$B/lsblk" "$R/target/release/lel-treegen"
stubbed() { # NAME FREE BYTES WANT_SUBSTRING WANT_WRITE(yes|no)
  fresh; rm -f "$W/mark"
  out=$(HOME=$W/home LEL_HOST=$HOST LEL_SCALES=0.1 STUB_FREE=$2 STUB_BYTES=$3 STUB_MARK=$W/mark PATH="$B:$PATH" \
    bash "$R/docs/projects/let-em-loose/1319-generate-tree.sh" "$W/data" 2>&1)
  wrote=no; [ -e "$W/mark" ] && wrote=yes
  if [[ $out == *"$4"* ]] && [ "$wrote" = "$5" ] && [ ! -e "$W/data/lel-1319/seed1319-scale0.1" ]; then echo "ok   $1"
  else echo "FAIL $1: want '$4' and write=$5, got write=$wrote"; sed 's/^/       /' <<<"$out"; bad=1; fi
}
report_case() { # NAME WANT_DATA_DISK: the last stubbed run's report keeps only role and I/O options
  r=$(cat "$W"/home/lel-1319/report-*.txt 2>/dev/null)
  if [ -n "$r" ] && [[ $r != *secret-share* && $r != *10.9.8.7* && $r != *someone* && $r != *"$W"* ]] \
    && [[ $r == *"data_mount: the data disk"* && $r == *"data_fstype: nfs4"* ]] \
    && [[ $r == *"data_mount_io_options: noatime,compress=zstd:3"* ]] \
    && grep -qxF "data_disk: $2" <<<"$r"; then echo "ok   $1"
  else echo "FAIL $1"; sed 's/^/       /' <<<"$r"; bad=1; fi
}
stubbed "nominal check refuses first"                 50000000000 1 "STOP: $W/data has 50000000000 bytes free" no
stubbed "nominal pass, actual plan too big: no tree" 100000000000 90000000000 "STOP: the plans hold 90000000000 bytes" no
stubbed "nominal pass, actual plan fits: writes"     100000000000 50000000000 "need_with_delta_and_margin: 60500000000" yes
report_case "report holds no mount path, address, user or local path" "model=StubModel size=1T rota=0 tran=nvme"
# Hardware facts are informational: when lsblk finds no disk or fails, the report says so and the run goes on.
export STUB_LSBLK=none
stubbed "lsblk finds no physical disk: still writes"  100000000000 50000000000 "need_with_delta_and_margin" yes
report_case "no physical disk: model reads unknown" "model=unknown size=1T rota=0 tran=unknown"
export STUB_LSBLK=fail
stubbed "lsblk fails: still writes"                   100000000000 50000000000 "need_with_delta_and_margin" yes
report_case "lsblk failing: every disk fact reads unknown" "model=unknown size=unknown rota=unknown tran=unknown"
unset STUB_LSBLK

# The pre-flight is read-only: whatever it concludes here (CI checkouts are not on origin/main),
# it creates nothing under HOME or the data dir and does not fetch.
fresh
git_dir=$(git -C "$(dirname "$GEN")" rev-parse --absolute-git-dir)
before=$(stat -c %Y "$git_dir/FETCH_HEAD" 2>/dev/null || echo none)
run "$W/data" >/dev/null
after=$(stat -c %Y "$git_dir/FETCH_HEAD" 2>/dev/null || echo none)
if [ -z "$(ls -A "$W/home" "$W/data" | grep -v ':$' | grep -v '^$')" ] && [ "$before" = "$after" ]; then
  echo "ok   pre-flight writes and fetches nothing"
else echo "FAIL pre-flight left files or fetched"; ls -laR "$W/home" "$W/data"; bad=1; fi
exit "$bad"
