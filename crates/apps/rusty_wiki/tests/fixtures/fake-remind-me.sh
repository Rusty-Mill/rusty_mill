#!/bin/sh
# Stands in for `rusty-remind-me export --template adr --project P --out DIR`.
# Project `empty` writes nothing and still succeeds, as a broken fetch can.
mkdir -p "$7" || exit 1
[ "$5" = empty ] && exit 0
printf '# Decisions\n' >"$7/README.md"
printf '# ADR-0001 %s\n' "$5" >"$7/0001-first.md"
