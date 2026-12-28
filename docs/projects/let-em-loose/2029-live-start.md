# First live `builder start` (card #1892 proof on card #2029)

Nano's go for ONE live start: 2026-12-28, thread messages on card #2029 (see its comment). Bound: one builder, one
Claude turn, 1800 s wall. Do not rerun without a new go. Nothing here runs from a cloud session.

Card #2029 is Ready and `design-approved`. The builder adds one line to `docs/projects/let-em-loose/README.md`.

## What you need on Hive (as `lel`)
1. `rusty_orch` and `bbp` built from `main` at or after `719d259` (the binaries in `/opt/lel/current/bin` predate #2690).
   Put them in a new directory, e.g. `$HOME/lel-bin`, with the other binaries copied from `/opt/lel/current/bin`
   (`lel-jail`, `rusty-mux-server`, `rusty-mux-ctl`). `rusty_orch builder start --help` must show `--live`.
2. A clean checkout of `Rusty-Mill/rusty_mill` at current `main` (`LEL_REPO`). The builder works from its HEAD.
3. A builder-role board token in a file (`LEL_BOARD_TOKEN`), for the main board (`LEL_BOARD_URL`). Never paste it into chat.
4. `lens check $HOME/builder-lens.json` ready. The Codex/Claude no-overage assertion lapsed 2026-12-25 for Codex; the
   script needs the Claude assertion to be ready and `claude auth status` to name that account.
5. `$STATE/builders` and `$STATE/wt` absent (move the 1894 run's aside) and no `~/live-start-2029`.

## Run (one step at a time)
Fetch the script and its handshake helper next to each other:
```bash
mkdir -p ~/live-start-files && cd ~/live-start-files
for f in 2029-hive-live-start.sh 1318-acp-handshake.py; do
  gh api -H "Accept: application/vnd.github.raw" "repos/Rusty-Mill/rusty_mill/contents/docs/projects/let-em-loose/$f?ref=main" > $f; done
chmod +x 2029-hive-live-start.sh; chown lel: . *   # needs your sudo; or copy them in as lel
```
Then, in tmux, as lel:
```bash
sudo -u lel -H env XDG_RUNTIME_DIR=/run/user/1005 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1005/bus \
  LEL_BIN=/home/lel/lel-bin LEL_REPO=/home/lel/rusty_mill LEL_BOARD_URL=https://board.baileyfam.us \
  LEL_BOARD_TOKEN=/home/lel/.config/lel-orch/board-token ./2029-hive-live-start.sh
```
Steps 0 to 4 are free (pre-flight, a dry-run plan from the board, mux server, a jailed handshake with no prompt). It stops
with `STOP: ...` on any failed check, before anything is written. It then asks you to type `RUN`. Step 5 takes the card,
opens BBP task `card-2029`, posts the claim and runs the one paid builder.

## After
Send Claude only: `~/live-start-2029/out/board-after.json`, the `state/candidate/tokens` fields of `row.json`, and the
`CARD CLAIMED` line. Never upload the whole `out/` directory. Claude then comments on #1892 and #2029 (the harvest) and
decides whether #1892's acceptance is covered. A candidate is not applied or merged by this run.

If the start dies midway the card may stay claimed on purpose: `builder start` undoes only a start that provably never
began (see its USAGE). Look at the card and `start.err` before doing anything; do not retake it by hand.
