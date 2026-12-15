# #1318 Paste-ready prompt for Nano: the D167 toy-claim run on BaileyAi

Status: 2026-11-26, ready to run from `main` once this runbook and the read-only fix (#1903) to the `rusty_orch builder sessions` command it uses (#1901, D199) are merged. All of #1318's PRs are merged: #1880, #1882, #1885, #1886, #1887, #1889 (S5) and #1890 (S6). The script checks for S6. This is the one paid run D167 approved: two builders, a 45-minute wall each, one claim. Claude calls go through your subscription login (D165). The defaults are in D197. The no-overage assertion you added on 2026-11-25 lapses on 2026-12-25, so the run has to happen before then, or you re-date the assertion first.

The work is a committed script, `1318-toy-run.sh`, plus a small helper, `1318-acp-handshake.py`. Nothing gets pasted into a terminal.

For the order to do it in (a free handshake pass first, then the paid pass) and how to check each done criterion, follow `1318-toy-run-walkthrough.md`.

## Before you start (Nano)
- **`claude-code-acp` installed for your user.** Use `npm install -g @zed-industries/claude-code-acp`, and pin the version you want. This is your own install, not a repository dependency (D197 item 5). The script records the version but never installs it.
- **`claude` logged in** as the account in your assertion.
- **A clean checkout of `main`** that includes all six slices.
- **No sudo during the run.** The script uses sudo for nothing. The first time, it builds the binaries and prints three `sudo install` lines for `/opt/lel/<sha>/bin`. Run them, then run the script again. `/opt/lel/current`, `/srv/lel` and the inbox board stay untouched.

## Run (on BaileyAi as baileyrd)
```
tmux new -s toy 'bash docs/projects/let-em-loose/1318-toy-run.sh; exec bash'
```
Use tmux so that a dropped terminal can't stop the read-back. The builders themselves are detached and keep running either way.

## What it does
0. **Read-only pre-flight.** It checks that it's on BaileyAi, not running as root, the tools are present, and the checkout is clean and on `origin/main` with S6 merged. It also checks that Landlock is active and the task is unused.
1. **Binaries.** It builds the five binaries (`bbp`, `rusty_orch`, `lel-jail`, `rusty-mux-server`, `rusty-mux-ctl`), or uses them if they're already in `/opt/lel/<sha>/bin`.
2. **Fail-closed checks.** `rusty_orch lens check` must report Claude "ready if logged in as <account>". That means your assertion is present and fewer than 30 days old. `claude auth status` must name that account. Either failure stops the run before anything is made.
3. **Its own mux server.** It starts a mux server in a delegated systemd user unit, `lel-toy-1318-mux`. That lets the builders' cgroups be made below it without root. Every STOP before step 6 stops this unit again.
4. **A no-cost handshake.** `claude-code-acp` starts under `lel-jail` with the builders' roots and answers `initialize` and `session/new`. No prompt is sent, so no model call is made. If the agent can't start in the jail, for example because it needs a write under `~/.claude`, the run stops here. Once every free check has passed, it asks you to type `RUN`. Anything else stops it with nothing made and nothing paid.
5. **Toy repo and claim.** It creates a fresh toy repo in `~/toy-1318/repo` (a stub `sweep` and one usage test), plus a claims task with its own BBP dir. As `architect` it posts the one claim: build `sweep --dry-run DIR DAYS` with tests. Then it checks that `rusty_orch builder sessions` reads the run's empty store. If it can't, the run stops before anything is paid, and a retry needs `TOY_TASK=toy-1318b`.
6. **The paid part.** It launches two `rusty_orch builder run`s at once on that claim. Each runs one Claude turn under a 45-minute wall. A builder's diff is posted only if it writes `.lel/submit` and the diff isn't empty (D188). You can watch the builders in the mux: session `lel-toy-1318`, window `builders`.
7. **Read-back.** It saves both stdout session rows, the persisted sessions (`sessions.jsonl`), both `acp.log`s, `bbp card`, `bbp why --claim` and `bbp verify` in `~/toy-1318/out`, checks the launch-pass rule, and stops the mux unit. The pass rule trusts the store, not stdout: a builder prints its row even when the final save failed. It needs exactly two persisted sessions for the claim, with different `n`, each `stored` or `failed` with the state and candidate its stdout row reports, and no `save:` note. A persisted `failed` session still passes (D197). Anything unreadable, missing or different is a `LAUNCH FAIL`, and the script exits 1 after keeping everything. The rule is `toy_verdict` in `1318-toy-verdict.sh`; `bash 1318-toy-verdict.test.sh` runs its offline fixtures.

## Done when
The script prints `LAUNCH PASS`:
- both rows ended `stored` or `failed` by D188's rule, none `running` or `aborted`;
- each has an `acp.log`;
- every session cgroup is empty;
- both agent slots are free.

A stored candidate is reported but not required (D197 item 6). Then send Claude `~/toy-1318/out`. Whether #1320 goes ahead stays your call (D167).

## Call-log witness (#1382, D1136, D1137)
Set `TOY_CALL_LOG=<absolute dir>` to also have orch read the gateway's call log after each builder session and post what it holds as host findings, including the ACP-versus-gateway count note (D1126). The gateway config must already name that directory as `lelPolicy.callLog` (a private, empty directory; the gateway refuses to start otherwise), and the script stops unless exactly one `lelPolicy` block holds exactly one direct `callLog: "<path>"` that resolves to that directory (`1318-call-log-check.sh`, fixture-tested). Unset, nothing changes. This is the one `--call-log` run D1137 approved; it posts no scoring evidence and needs no witness credential.

## If it stops
A STOP before step 6 makes no paid call. Fix what it names and run the script again (use `TOY_TASK=toy-1318b` if it asks): the task dir is only made in step 5. After step 6 has started, don't rerun: D167 approved one run. Send the output dir instead.

## Result
**First paid run, 2026-11-30 14:52Z (`toy-1318`): launch failure, 0 spent.** Both builders failed at `session/prompt` with `EAI_AGAIN`: the jail couldn't read the resolver config. Fixed by PR #2007 (D318, D319). D320 allowed one rerun.

**Rerun, 2026-12-01 19:12Z, commit `c3ee4612d490`, `TOY_TASK=toy-1318b`: `LAUNCH PASS`.**

`LAUNCH PASS` covers launch, persistence and log rendering only. It does not establish that a builder could use a shell or that any candidate is accepted: neither builder ran a shell, git or its tests (item 1 below), and no candidate was verified or accepted.
- The free pass was clean: the jailed DNS check resolved, and the handshake passed with claude-code-acp 0.16.2 on node v20.20.2.
- Row 1: candidate 3, `stored`, about 3m42s. Row 2: candidate 5, `stored`, about 4m09s. Both ended `[stop] end_turn`.
- Tokens: 0 in and 0 out on both rows, because the adapter reported no usage (`[usage] not reported`). The real spend isn't known to orch.
- Both `acp.log`s render as readable lines.
- Criteria 1 and 3 (launch and `acp.log`) are measured by this run. Criteria 2 and 4 rest on CI, not on this run:
  - The merge-queue run that produced `c3ee4612d490` (CI run 46665121229) passed `required-gate` but skipped "Orch BBP confined acceptance (Linux)". No acceptance result exists for that exact commit.
  - On #2007's last PR head, `4568fd20`, the job passed (run 46515028006, job 142203468847).
  - On this PR's head `b9aafe533`, a descendant of `c3ee4612d490` with later main changes, all three cases passed: `builder-stored`, `builder-mux-restart` and `builder-deadline` (run 46730443486, job 142940832529).
  - So the acceptance evidence brackets the run commit rather than matching it exactly.

What the read-back flagged:
1. **No shell in the jail.** Every Terminal call failed. The jail has no `/dev` or `/tmp`, so `/etc/profile`'s `>/dev/null` aborts the shell. Neither builder ran git or its tests. This is not a D290 regression: no jail root has ever covered `/dev` or a temp dir. D290's minimal root only turns EACCES into ENOENT. Fix: D351.
2. **No brief.** The brief is board message 1, which a builder can't read (fix: D352). Each builder guessed the rules, and they disagree: candidate 3 exits 1 on a bad DAYS and has 11 tests, candidate 5 exits 2 and has 8 tests.
3. **The task card has no candidate. This is expected.** `bbp card` is the task card, and its `candidate` field is used only in stage mode. In claims mode each claim tracks its own candidate, so `bbp why --claim` shows candidates 3 and 5, with 5 as the claim's current one. The script's closing hint pointed at the task card's `.current`, a field that doesn't exist. It now names `bbp why --claim`.
4. **No usage figures. This is expected (D187 item 2).** claude-code-acp 0.16.2 doesn't put `usage` in the prompt result. This doesn't affect D167 or `no_overage`, because that assertion checks the account before launch and doesn't count tokens.
5. **Release note** (fix: D353). Each row has the note "the mux refused: exited: the block's program is no longer running". The block had already exited when orch went to close it.
6. **Attempts to get around the jail.** With permissions auto-allowed (D101, D187), builder 1 tried `Edit /etc/profile` and `mknod /dev/null`. The jail refused both, which is expected: the jail is the boundary, not the permission prompt (D101). Item 1 is almost certainly what made it try.
