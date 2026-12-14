#!/usr/bin/env bash
# Mill Board deploy: build a git ref, back up the store, swap the binary, check /health, roll back.
#
#   deploy.sh [--dry-run] <git-ref>      run from a rusty_mill checkout, on the host that serves the board
#
# Steps: resolve the ref, build rusty_mill_board (release), take the SQLite backup (the board's own
# backup unit), keep the running binary as rusty_mill_board.prev, install, restart, poll /health.
# Any failure after the swap restores .prev and restarts. The board's UI is embedded in the binary,
# so there is no separate web build. --dry-run prints every step and changes nothing.
# Settings (all optional): MILL_BOARD_INSTALL_DIR (/usr/local/bin), MILL_BOARD_UNIT (mill-board),
# MILL_BOARD_BACKUP_UNIT (mill-board-backup.service), MILL_BOARD_HEALTH_URL
# (http://127.0.0.1:8787/health), MILL_BOARD_HEALTH_TRIES (15, one per 2 s), MILL_BOARD_SUDO (sudo).
# Nothing from board.env is read or printed.
set -Eeuo pipefail # -E: the ERR trap (rollback) also fires inside run()
shopt -s inherit_errexit

die() {
    echo "mill-board-deploy: $*" >&2
    exit 1
}

dry=0
if [[ ${1:-} == --dry-run ]]; then
    dry=1
    shift
fi
[[ $# -eq 1 ]] || die "usage: deploy.sh [--dry-run] <git-ref>"
ref=$1

bin_dir=${MILL_BOARD_INSTALL_DIR:-/usr/local/bin}
unit=${MILL_BOARD_UNIT:-mill-board}
backup_unit=${MILL_BOARD_BACKUP_UNIT:-mill-board-backup.service}
health=${MILL_BOARD_HEALTH_URL:-http://127.0.0.1:8787/health}
tries=${MILL_BOARD_HEALTH_TRIES:-15}
sudo=${MILL_BOARD_SUDO-sudo}
[[ $tries =~ ^[1-9][0-9]*$ ]] || die "MILL_BOARD_HEALTH_TRIES must be a positive whole number"
target=${CARGO_TARGET_DIR:-$PWD/target}/release/rusty_mill_board
live=$bin_dir/rusty_mill_board

step() { echo "mill-board-deploy: $*"; }
# Run a command, or only print it under --dry-run.
run() {
    if ((dry)); then echo "  [dry-run] $*"; else "$@"; fi
}

git rev-parse --is-inside-work-tree >/dev/null 2>&1 || die "run from a rusty_mill checkout"
step "resolve $ref"
if ((dry)); then
    step "dry run: not fetching, so only refs already local resolve"
else
    git fetch --quiet origin || die "git fetch failed"
fi
sha=$(git rev-parse --verify --quiet "$ref^{commit}") || sha=$(git rev-parse --verify --quiet "origin/$ref^{commit}") ||
    die "cannot resolve '$ref'"
step "commit ${sha:0:12}"
if ! ((dry)); then
    [[ -z $(git status --porcelain --untracked-files=no) ]] || die "working tree has uncommitted changes"
fi
run git checkout --quiet --detach "$sha"

step "build release"
run cargo build --release --locked -p rusty_mill_board

step "back up the store (before the swap)"
run $sudo systemctl start "$backup_unit"

step "keep the running binary as rusty_mill_board.prev"
had_live=0
if [[ -f $live ]] || ((dry)); then
    had_live=1
    run $sudo cp -p "$live" "$live.prev"
fi

rollback() {
    trap - ERR
    echo "mill-board-deploy: FAILED, rolling back" >&2
    if ((had_live)); then
        $sudo install -m 755 "$live.prev" "$live" && $sudo systemctl restart "$unit" ||
            echo "mill-board-deploy: rollback failed: restore $live.prev by hand" >&2
    else
        echo "mill-board-deploy: no previous binary to restore" >&2
    fi
    exit 1
}

step "install and restart $unit"
((dry)) || trap rollback ERR
run $sudo install -m 755 "$target" "$live"
run $sudo systemctl restart "$unit"

step "check $health (up to $tries tries)"
if ((dry)); then
    echo "  [dry-run] curl -fsS $health"
else
    ok=0
    for ((i = 1; i <= tries; i++)); do
        if curl -fsS --max-time 5 "$health" >/dev/null 2>&1 && $sudo systemctl is-active --quiet "$unit"; then
            ok=1
            break
        fi
        sleep 2
    done
    ((ok)) || rollback
fi
trap - ERR
step "deployed ${sha:0:12}; rollback copy: $live.prev"
