# First live `builder start` (card #1892 proof on card #2029)

Nano's go for ONE live start: 2026-12-28, thread messages on card #2029 (see its comment). Bound: one builder, one
Claude turn, 1800 s wall. Do not rerun without a new go. Nothing here runs from a cloud session.

Authority: the `design-approved` tag on #2029 was added by an agent after Nano's relayed go (card comment); it does not authorize anyone else to run or spend. Only Nano types `RUN`.

Card #2029 is Ready and `design-approved`. The builder adds one line to `docs/projects/let-em-loose/README.md`.

## What you need on Hive (as `lel`)
1. `rusty_orch` and `bbp` built from `main` at or after `719d259` (the binaries in `/opt/lel/current/bin` predate #2690).
   Put them in a new directory, e.g. `$HOME/lel-bin`, with the other binaries copied from `/opt/lel/current/bin`
   (`lel-jail`, `rusty-mux-server`, `rusty-mux-ctl`). `rusty_orch builder start --help` must show `--live`.
2. A clean checkout of `Rusty-Mill/rusty_mill` (`LEL_REPO`) at the reviewed commit (`LEL_COMMIT`, full sha, which must
   contain #2690). The script stops if HEAD differs. Fetch this script and the handshake from that same commit, not `main`.
   `LEL_PINS` holds exactly one `<sha256>  <canonical absolute path>` line for each of: `bbp`, `rusty_orch`, `lel-jail`,
   `rusty-mux-server`, `rusty-mux-ctl`, `builder-lens.json`, the gateway config and the gateway executable, and this
   directory's `2029-hive-live-start.sh`, `2029-live-start-lib.sh` and `1318-acp-handshake.py`, and nothing else. `LEL_PINS_SHA256` is the digest of that file itself, reviewed by someone other than whoever built the binaries, so that a
   changed binary cannot be legitimised by rewriting its row; the script checks it at start and after `RUN`. The script
   parses it strictly (no substring matches, no duplicates, no extras) and checks it again just before `RUN`.
3. A builder-role board token in a file (`LEL_BOARD_TOKEN`), for the main board, reached at `LEL_BOARD_URL`. `rusty_orch` speaks plain `http://` only (its client rejects `https://`), so the URL must be `http://127.0.0.1:<port>` (or `localhost`, `[::1]`) with no path or userinfo, a protected tunnel to the board such as an SSH port forward. The script stops on anything else, and on a token file that is not one plain token line. Which tunnel to use is Nano's call. Never paste it into chat.
4. `lens check $HOME/builder-lens.json` ready. The Codex/Claude no-overage assertion lapsed 2026-12-25 for Codex; the
   script needs the Claude assertion to be ready and `claude auth status` to name that account.
5. `$STATE/builders` and `$STATE/wt` absent (move the 1894 run's aside) and no `~/live-start-2029`.

## Run (one step at a time)
Fetch the script and its handshake helper next to each other:
```bash
mkdir -p ~/live-start-files && cd ~/live-start-files
for f in 2029-hive-live-start.sh 2029-live-start-lib.sh 1318-acp-handshake.py; do
  gh api -H "Accept: application/vnd.github.raw" "repos/Rusty-Mill/rusty_mill/contents/docs/projects/let-em-loose/$f?ref=$LEL_COMMIT" > $f; done
chmod +x 2029-hive-live-start.sh; chown lel: . *   # needs your sudo; or copy them in as lel
```
Check the script against the digest you took from the reviewed commit (`sha256sum 2029-hive-live-start.sh`), then, in tmux, as lel:
```bash
sudo -u lel -H env XDG_RUNTIME_DIR=/run/user/1005 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1005/bus \
  LEL_BIN=/home/lel/lel-bin LEL_REPO=/home/lel/rusty_mill LEL_BOARD_URL=http://127.0.0.1:<port> \
  LEL_BOARD_TOKEN=/home/lel/.config/lel-orch/board-token \
  LEL_COMMIT=<reviewed full sha> LEL_PINS=/home/lel/live-start.sha256 \
  LEL_LIB_SHA256=<sha256 of 2029-live-start-lib.sh from the reviewed commit> \
  LEL_PINS_SHA256=<sha256 of the pins file, reviewed out of band> ./2029-hive-live-start.sh
```
Steps 0 to 4 are free (pre-flight, a dry-run plan from the board, mux server, a jailed handshake with no prompt). It stops
with `STOP: ...` on any failed check, with no Board or BBP write and no model call. Steps 0 to 4 do write scratch files under `~/live-start-2029` and run a mux server in a systemd scope, which the script stops on exit; a cancelled run leaves only those files. It then asks you to type `RUN`, and after you do it checks the commit, clean tree, pins, token file and gateway listener (exactly one process on exactly `LEL_GATEWAY`, default `127.0.0.1:18412`) again before the first Board write; if anything changed while it waited it stops with nothing claimed or paid. Step 5 passes the dry run's card id, revision and brief digest to the live start (`--expect-id`, `--expect-rev`, `--expect-brief-sha256`; shown in the `RUN` prompt and kept in shell variables), which refuses before the take if the card was edited since. It then takes the card,
opens BBP task `card-2029`, posts the claim and runs the one paid builder.

## After
Send Claude only: `~/live-start-2029/out/board-after.json`, the `state/candidate/tokens` fields of `row.json`, and the
`CARD CLAIMED` line. Never upload the whole `out/` directory. Claude then comments on #1892 and #2029 (the harvest) and
decides whether #1892's acceptance is covered. A candidate is not applied or merged by this run.

If the start dies midway the card may stay claimed on purpose: `builder start` undoes only a start that provably never
began (see its USAGE). Look at the card and `start.err` before doing anything; do not retake it by hand.
