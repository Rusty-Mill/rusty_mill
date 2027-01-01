#!/bin/sh
# Stands in for `rusty_wiki mount <store> <point>`; the store's name picks what happens.
case "$2" in
    *fail*) exit 3 ;;
    *slow*) cat >/dev/null; sleep 2 ;;
    *) echo "mounted read-only on X:"; cat >/dev/null ;;
esac
