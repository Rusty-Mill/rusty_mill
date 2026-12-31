#!/bin/sh
# Stands in for `rusty-remind-me export --template adr --project P --out DIR`.
# The name it is run by picks a way to succeed with an export that is not whole.
# `seal FILE` writes remind-me's seal line: the SHA-256 of every byte before it.
seal() {
  hash=$(sha256sum <"$1") && printf '<!-- remind-me sha256:%s; verify: sed '"'"'$d'"'"' FILE | sha256sum -->\n' "${hash%% *}" >>"$1"
}
index() {
  { printf '| ADR | Title |\n|---|---|\n' && for f; do printf '| [ADR](%s) | t |\n' "$f"; done; } >"$out/README.md" && seal "$out/README.md"
}
adr() { printf '# ADR %s\n' "$project" >"$out/$1" && seal "$out/$1"; }
project=$5 out=$7
mkdir -p "$out" || exit 1
case ${0##*/} in
  nothing) ;;
  no-rows) index ;;
  short) index 0001-first.md 0002-second.md && adr 0001-first.md ;;
  extra) index 0001-first.md && adr 0001-first.md && adr 0009-stray.md ;;
  twice) index 0001-first.md 0001-first.md && adr 0001-first.md ;;
  altered) index 0001-first.md && adr 0001-first.md && sed -i '1s/ADR/adr/' "$out/0001-first.md" ;;
  cut) index 0001-first.md && adr 0001-first.md && printf '# ADR' >"$out/0001-first.md" ;;
  *) index 0001-first.md && adr 0001-first.md ;;
esac
