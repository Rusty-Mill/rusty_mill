#!/usr/bin/env bash
# No downloads or real data: run with Docker's network disabled.
set -euo pipefail
protoc --version
git --version
python3 --version
gcc --version
pkg-config --exists xkbcommon wayland-client x11 xrandr xi alsa gtk+-3.0 webkit2gtk-4.1 dbus-1
[[ -z "$(getcap /usr/bin/gnome-keyring-daemon)" ]]
export HOME
HOME="$(mktemp -d)"
trap 'rm -rf "$HOME"' EXIT
timeout 20s dbus-run-session -- bash -euc '
    printf "ci-smoke\\n" | gnome-keyring-daemon --unlock --components=secrets
    gdbus introspect --session --dest org.freedesktop.secrets \
      --object-path /org/freedesktop/secrets >/dev/null
'
