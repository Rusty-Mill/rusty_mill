# Start a builder by hand: `rusty_orch builder run` (card #1894)

Source of truth: `USAGE` and `options()` in
`crates/apps/rusty_orch/crates/rusty_orch/src/builder.rs` (PR #1889, #1318 S5; `rerun` is D398/D399,
#1635). `rusty_orch builder run --help` prints the same text. Every flag below is in that file's `FLAGS`
list. Linux only.

## What it takes: a BBP claim, not a Mill Board card

`builder run` knows nothing about Mill Board cards. It runs one builder session on one **BBP claim**:
`--dir <bbp dir> --task <task> --claim <message id>`. To start a builder for a card, post the card's
work as a claim on a BBP task first (`bbp mcp`, `post` with `kind: "claim"`; the toy script's step 5 in
`1318-toy-run.sh` is the working example) and pass the number it returns as `--claim`. Nothing links the
card to the claim today; the board watcher (#1892) is where that mapping belongs. Name the card in the
claim text so the trail is readable.

## Command

```
rusty_orch builder run <lens.json> \
  --bbp <bbp> --dir <bbp dir> --task <task> --claim <id> \
  --state <orch state dir> --repo <git repo> --base <commit> \
  --cgroup-parent <dir> --slots <dir> --mux-ctl <rusty-mux-ctl> \
  --gateway <ip:port> --token-key <pem> --token-kid <kid> --lens-policy <lens>.toml
```

Required (a missing one stops at parse time, before any model call):

| Flag | Meaning |
|---|---|
| `<lens.json>` | First positional: orch lens config (needs `builders` limits and a provider; see the toy script's `$CFG`). |
| `--bbp` | The `bbp` binary. |
| `--dir`, `--task` | The board's BBP directory and task. |
| `--claim` | Numeric BBP message id of the claim. |
| `--state` | Orch state dir (store and `tokens/`). |
| `--repo`, `--base` | Git repo and the commit the session's worktree starts from. |
| `--cgroup-parent` | The board's `lel-store-<scope>` cgroup, from `bbp cgroup-scope --dir <dir>`, delegated to this user. |
| `--slots` | Agent slot directory (holds `capacity`, e.g. `agents=2 validators=1`). |
| `--mux-ctl` | The `rusty-mux-ctl` binary. |
| `--gateway` | Literal `ip:port` (no names, no port 0) of the model gateway, e.g. `127.0.0.1:18412`. |
| `--token-key`, `--token-kid` | orch's P-256 PKCS#8 PEM signing key and its id in the gateway's JWKS. |
| `--lens-policy` | The builder lens policy file the token is bound to. |

Optional: `--mux-socket <path>`, `--jail <lel-jail>` (default `lel-jail` on PATH), `--read <dir>`
(repeatable), `--call-log <abs dir>` (gateway call log; posts host findings, D401), `--call-meter-experiment <name>`,
`--workspace <abs root/project>` with `--free-floor-bytes <n>` (layered workspace, #1380; default floor 40 GiB).

Related commands: `builder rerun` (same flags; fresh session on a claim that already has an ended one,
refused if none or one is live), `builder sessions <lens.json> --dir --task --state [--claim]` (read-only,
D199), `builder reconcile <lens.json> --dir --task --state --mux-ctl [--mux-socket]` (ends sessions a crash left stuck).

## Cost and limits

It makes real model calls through the gateway's login, one ACP turn per session, bounded by
`builders.builder_wall_secs` in the lens config. A candidate is posted only if the agent wrote
`.lel/submit` and the diff is non-empty (D188). Paid calls need Nano's go (given 2026-12-19 for these
proof cards). `lens check` must report the provider ready (the no-overage assertion lapses 2026-12-25).

## Confirm it started

1. stdout is one JSON session row when the session ends; `builder run` blocks until then, so run it in tmux.
2. While running, the mux has a block for the agent (`rusty-mux-ctl`, session `lel-<task>`, window `builders`).
3. Afterwards, from the store rather than stdout:
   `rusty_orch builder sessions <lens.json> --dir <dir> --task <task> --state <state> --claim <id>`
   shows a row with `stored` or `failed`, and `<state>/` has an `acp.log` for it.
4. `bbp card` / `bbp why --claim <id>` show the posted candidate, if any.

## Hive (checked 2026-12-22, read-only)

- Verified: Linux (Fedora) with cgroup v2, Landlock, node >= 22; the five binaries in `/opt/lel/current/bin`;
  all flags in this doc exist in `builder run --help`; the gateway listens on `127.0.0.1:18412`.
- The gateway, lens config, orch state (`/srv/lel/orch-state`), BBP and slots dirs and the signing key
  (`/home/lel/.config/lel-orch/keys/orch-20261216.pem`, so `--token-kid orch-20261216`) belong to user
  `lel`, mode 0700/0640. Builders therefore run as `lel`, with `lel`'s lingering user manager
  (uid 1005): use `sudo -u lel -H env XDG_RUNTIME_DIR=/run/user/1005 DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1005/bus ...`.
- `/srv/lel` is not writable by `lel`. `/srv/lel/lens.json` is a multi-lens config that fails `lens check` for
  builders (`proposers: at least 3 different providers required`); use a minimal builder config such as
  `/home/lel/builder-lens.json` (one provider, one lens, `builders` limits), which passes.
- `claude-agent-acp` (0.119.0) is installed under `/home/lel/.local/bin`, which is not on `sudo`'s PATH:
  put it on PATH. `claude` is logged in as `lel`.
- Not verified: the gateway watches `<state>/tokens/revoked.jsonl`, and whether `/srv/lel/orch-state`
  holds an earlier run's `builders/` or `wt/`. `1894-hive-builder-run.sh` checks both and stops if wrong.

`1894-hive-builder-run.sh` is the Hive launcher: one builder, a throwaway toy claim, run as `lel`.

## First Hive run (2026-12-22, `LAUNCH PASS`)

Run by Nano as `lel` with `1894-hive-builder-run.sh` (one builder, toy claim, one paid turn):
free handshake ok, claim 1, session 1 `stored` with candidate 3, 53665 tokens in and 567 out, about 10 seconds.
- This proves launch, persistence and the `builder sessions` read-back on Hive. It does not show the
  candidate is correct: no tests ran on it and no candidate was verified or accepted.
- The row carried two notes: the mux refused `archive-block` ("this server keeps no state directory") and
  `release` ("the block's program is no longer running"). The launcher starts its mux with `--no-state`, as the
  toy run does, so both are expected; the session still ended `stored`.

## Example for card #1893 (the first-proof card)

#1893's work: add one line to `docs/projects/let-em-loose/README.md`. Its claim text:
`Card #1893: add the line "First-proof: builder took a card and shipped it, 2026-12-19." to docs/projects/let-em-loose/README.md; one file, no new file.`
The card has since been done by a cloud session (PR #2491), so this is the recipe, not a pending run.
Replace each `$...` with the host's value:

```bash
rusty_orch builder run "$CFG" --bbp "$BIN/bbp" --dir "$D" --task "$TASK" --claim "$CLAIM" \
  --state "$STATE" --repo "$HOME/dev/rusty_mill" --base "$(git -C "$HOME/dev/rusty_mill" rev-parse origin/main)" \
  --cgroup-parent "$CG/$(bbp cgroup-scope --dir "$D")" --slots "$SLOTS" \
  --mux-ctl "$BIN/rusty-mux-ctl" --mux-socket "$SOCK" --jail "$BIN/lel-jail" \
  --gateway 127.0.0.1:18412 --token-key "$KEY" --token-kid "$KID" --lens-policy "$POLICY"
```
