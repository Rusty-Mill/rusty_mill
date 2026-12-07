#!/usr/bin/env bash
# No downloads or real data: run with Docker's network disabled.
set -euo pipefail
protoc --version
git --version
python3 --version
gcc --version
objdump --version | sed -n '1p'
valgrind --version
valgrind --tool=memcheck --error-exitcode=99 /bin/true
pkg-config --exists xkbcommon wayland-client x11 xrandr xi alsa gtk+-3.0 webkit2gtk-4.1 dbus-1
[[ -z "$(getcap /usr/bin/gnome-keyring-daemon)" ]]
export HOME
HOME="$(mktemp -d)"
# This script runs in a disposable docker run --rm container. Let container teardown
# remove HOME after D-Bus and the keyring stop; they can still write during shutdown.
timeout 20s dbus-run-session -- bash -euc '
    printf "ci-smoke\\n" | gnome-keyring-daemon --unlock --components=secrets
    alias_reply=$(gdbus call --session --dest org.freedesktop.secrets \
      --object-path /org/freedesktop/secrets --method org.freedesktop.Secret.Service.ReadAlias default)
    if [[ ! $alias_reply =~ (/org/freedesktop/secrets/collection/[[:alnum:]_]+) ]]; then
        echo "No default keyring collection" >&2
        exit 1
    fi
    locked=$(gdbus call --session --dest org.freedesktop.secrets \
      --object-path "${BASH_REMATCH[1]}" --method org.freedesktop.DBus.Properties.Get \
      org.freedesktop.Secret.Collection Locked)
    if [[ $locked != "(<false>,)" ]]; then
        echo "Default keyring collection is not unlocked" >&2
        exit 1
    fi
'
