#!/bin/sh
# Stands in for `rusty-remind-me export --template adr --project P --out DIR`.
# The name it is run by picks a way to succeed while the export is incomplete.
seal='<!-- remind-me sha256:0; verify: fake -->'
index() { printf '| ADR | Title |\n|---|---|\n' && for f; do printf '| [ADR](%s) | t |\n' "$f"; done && printf '%s\n' "$seal"; }
adr() { printf '# ADR %s\n%s\n' "$1" "$seal"; }
mkdir -p "$7" || exit 1
case ${0##*/} in
  nothing) ;;
  no-rows) index >"$7/README.md" ;;
  short) index 0001-first.md 0002-second.md >"$7/README.md" && adr "$5" >"$7/0001-first.md" ;;
  extra) index 0001-first.md >"$7/README.md" && adr "$5" >"$7/0001-first.md" && adr "$5" >"$7/0009-stray.md" ;;
  cut) index 0001-first.md >"$7/README.md" && printf '# ADR' >"$7/0001-first.md" ;;
  *) index 0001-first.md >"$7/README.md" && adr "$5" >"$7/0001-first.md" ;;
esac
