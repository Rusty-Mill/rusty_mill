# #1806: commit the #1320 run scripts (and read the golden cases)

Two parts. Section 1 is for Nano to run now. Section 2 is a prompt to paste into Claude
Code on BaileyAi.

## 1. For Nano: which golden cases failed on 2026-12-14

The golden runner writes one `FAIL <case>: <why>` line per failed case into the
host-only holdout log. Lenses see only the summary, and no model may see golden inputs
or outputs, so read this yourself. If you tell me which case names failed, I need only
the names.

```bash
H=$(printf %s dedup-1320 | sha256sum | cut -d' ' -f1)
sudo ls -l /srv/lel/bbp/holdout-logs/"$H"/
sudo rg -n "^FAIL " /srv/lel/bbp/holdout-logs/"$H"/
```

If `/srv/lel/bbp` is not where the #1320 task lives, find the log with
`sudo find /srv/lel -path "*holdout-logs/$H/run-*.log"`.

## 2. Prompt for Claude Code on BaileyAi

Paste everything between the lines.

---

Commit the Let Em Loose #1320 stage-1 run scripts from `~/run-1320-preflight/draft/`
into the rusty_mill repo, with three bugs fixed and an offline test. Card #1806.

Rules:
- Work in `~/rusty-mill` on a new branch `claude/lel-1806-run-scripts` from
  `origin/main`. Put the files in `docs/projects/let-em-loose/1320/`.
- Use `rg`, not grep. Don't use `exec bash`.
- Never open, print or copy a holdout test body, a golden case, or a holdout log:
  nothing under `/srv/lel/dedup-manager-holdout/`, `/srv/lel/bbp/holdout-logs/`,
  `/srv/lel/holdout-gen-log` or `~/holdout-gen-log` (D261). Handle them by path only.
- Before committing, check every file for tokens, keys, passwords and private hosts
  with `rg -n -i "token|secret|key|password|bearer"`. Replace a real value with an
  environment variable and say so in the PR. Don't commit `*.env` or credential files.
- No run, no model call, no change to `/srv/lel` or `/opt/lel`. Make no BBP or board
  write.

Steps:
1. List `~/run-1320-preflight/draft/` and say what each file is. Commit the run script
   (`1320-stage1-run.sh`), the resume script (`1320-stage1-resume.sh`), the dry freeze
   (`dry-freeze-1320b.sh`) and the profiles, roster and policy files they read.
2. Fix three bugs found in the 2026-12-14 run:
   a. The builder-cost summary exits with an error when no builder ran. It should print
      "no builders" and carry on.
   b. The watcher waited a fixed 90 minutes. It should end as soon as the lens run and
      every builder have ended, with the 90 minutes kept only as an upper limit.
   c. The resume script resumes once only. It should resume until the run ends or a
      limit is reached, and print each resume.
3. Add a golden read-back step at the end of the run script: it prints, for Nano's
   terminal only, the `FAIL <case>` names from the task's holdout log
   (`<bbp dir>/holdout-logs/<sha256 of the task id>/run-*.log`), and the reason text only
   when run with `--golden-reasons`. It never copies the log into the repo, a lens
   artifact, the board or remind-me. Don't run it on a real log yourself.
4. Add `1320-run-lib.test.sh`, in the style of `1092-board-lib.test.sh`: fixture logs
   and fake commands written by the test itself, covering 2a, 2b, 2c and the read-back.
   It must pass with no network and no `/srv/lel`.
5. Run `bash -n` on every script and run the test. Open a PR titled
   "LEL #1806: commit the #1320 run scripts with three fixes", request review from
   dottiusmaximus, and don't merge it. Tell me the PR link.

---
