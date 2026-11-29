#!/bin/bash
# Offline refusal checks for 1319-generate-tree.sh: no build, no generation, no host, no network.
# Every case stops in the read-only pre-flight; the last checks that the pre-flight wrote nothing.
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
