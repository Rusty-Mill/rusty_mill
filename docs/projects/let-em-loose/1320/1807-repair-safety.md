# #1807: repair the holdout safety test on BaileyAi

For Nano, on BaileyAi, as baileyrd. Bash. No paid model calls: the local models on
llama-swap only. Nothing here touches the BBP log or the board.

Why this way: no Claude session reads or edits holdout test bodies (D261), and nobody
edits a test body by hand (1236 design section 6). The generator's repair mode asks the
author model to rewrite only `safety.py`, the Qwen reviewer leak-reviews it, and the
other three files and the profile set stay byte-identical. It prints names, sizes,
hashes and flag counts only.

## 1. Get the generator and test it

```bash
B=claude/lel-1320-followup
git -C ~/rusty-mill fetch origin "$B"
git -C ~/rusty-mill worktree add ~/lel-1807 FETCH_HEAD
cd ~/lel-1807/docs/projects/let-em-loose/1236
python3 -m unittest holdout_gen_test        # expect: OK
```

## 2. Repair safety.py into a staging folder

```bash
LLAMA_SWAP=192.168.10.104:8080 python3 -I holdout_gen.py \
  --intent /srv/lel/dedup-manager/INTENT.md \
  --from /srv/lel/dedup-manager-holdout \
  --repair safety.py \
  --defect "crashes when the app reports no duplicate groups; no groups is a valid answer to check, not a crash" \
  --out ~/holdout-v2 --log ~/holdout-gen-log
```

Expect `match.py`, `image.py`, `resume.py` and the `profiles` line marked `(unchanged)`
(compared byte for byte with `--from`) and a new hash for `safety.py`. Exit 1 with "still flagged" means the reviewer kept flagging the new file:
rerun with `--rounds 5`, or stop and tell me. If gpt-oss keeps failing, the script swaps
author and reviewer itself (D264).

## 3. Your spot-check

Read `~/holdout-v2/safety.py` yourself (the one human check, #596 V2). Look for: it
treats an empty group list as a result to check, it still covers always 1 and 2, never
1 to 3 and reversibility, and it says nothing about how to build the app.

## 4. Put it in place, keeping the old file

The backup goes outside the suite root, because everything inside the root is part of
the digest. The golden set inside the root is not touched.

```bash
S=/srv/lel/dedup-manager-holdout/safety.py
sudo cp -p "$S" /srv/lel/safety.py.v1-2026-12-14
sudo install -o "$(stat -c %U "$S")" -g "$(stat -c %G "$S")" -m "$(stat -c %a "$S")" ~/holdout-v2/safety.py "$S"
sha256sum ~/holdout-v2/safety.py "$S"        # the two hashes match
```

## 5. Record the new digest

Rerun the dry freeze you used before the 2026-12-14 run
(`~/run-1320-preflight/draft/dry-freeze-1320b.sh`) on a fresh scratch folder. The
holdout digest changes from `dfa3007f…` to a new one. Post it on #1807 and #600. #1806
commits that script, so later freezes come from the repo.

## 6. Clean up

```bash
git -C ~/rusty-mill worktree remove ~/lel-1807
```

Keep `~/holdout-v2` and `~/holdout-gen-log` until the next run has passed the safety
profile.
