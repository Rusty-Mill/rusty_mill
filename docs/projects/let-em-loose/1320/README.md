# #1320 blocker fix: DRAFT for Nano's approval. Holdout profiles applied by Nano; the run has not started.

## Files (this dir: inputs; scripts are one level up)
- holdout.profiles.json : replaces /srv/lel/dedup-manager-holdout.profiles.json
- profiles.json, roster.json, builder.toml, lens.json, lenses/ : inputs for the run
- 1320-stage1-run.sh : the run (stops unless LAUNCH is typed)
- dry-freeze-1320b.sh : records the new holdout digest

## Toolchain read root
One path, read-only: /opt/lel/rust-1.98.1 (a root-owned copy of the pinned rustup toolchain, the repo's rust-toolchain.toml).
Safe: compiler and std only; no credentials or registry; the sandbox cannot write it; no network is added.
Not ~/.cargo (can hold registry tokens) and not a path under $HOME (orch-runner can't read it; rustup can change it).
No registry or mirror: CARGO_HOME=.cargo-home inside the checkout, CARGO_NET_OFFLINE=true. std only.
Builders: the run script passes the same dir with `--read` and puts its bin on PATH.
The digest changes because read_roots and env are part of the frozen holdout profile set.

## Apply (only after approval; bash on ai)
1. sudo cp -a ~/.rustup/toolchains/1.98.1-x86_64-unknown-linux-gnu /opt/lel/rust-1.98.1
   sudo chown -R root:root /opt/lel/rust-1.98.1 && sudo chmod -R go-w /opt/lel/rust-1.98.1 && sudo restorecon -R /opt/lel/rust-1.98.1
2. sudo cp -p /srv/lel/dedup-manager-holdout.profiles.json /srv/lel/dedup-manager-holdout.profiles.json.pre-rust
   sudo cp ~/src/rusty_mill/docs/projects/let-em-loose/1320/holdout.profiles.json /srv/lel/dedup-manager-holdout.profiles.json
3. bash ~/src/rusty_mill/docs/projects/let-em-loose/dry-freeze-1320b.sh        # gives HOLDOUT_DIGEST
4. tmux new -s s1 'EXPECT_DIGEST=<digest> bash ~/src/rusty_mill/docs/projects/let-em-loose/1320-stage1-run.sh; exec bash'
Undo: copy the .pre-rust file back; the toolchain dir can stay or be moved aside.

## Tested (scratch only, no model call; see CHANGELOG.md)
- Toolchain as the only extra read root: cargo build and test pass in bbp's sandbox and in lel-jail. Without it: "Permission denied".
- bbp open with the draft files (throwaway task): digest dfa3007f..., all six roles assigned.
- Hand-made stub candidate: build runner Passed; holdout runner fails it as expected; verify clean; inbox empty.
- The script's preflight and step 1 (jailed Node 24 handshake, "handshake ok"), extracted and run; diff listing with jq.
- lens check on lens.json; `bash -n`.

## Not tested
- The lens runs (design and verdict) and their call counting.
- A real Claude builder turn: gateway and token use, acp.log, orch storing the candidate.
- The stop rules on real data. The script as a whole has never run end to end.

## Differences from repo conventions
1. Read root outside /usr in holdout and build profiles (the toy and smoke sets use system roots only).
2. No dependency mirror (D187 item 4 says: vendored from the repo's lock file; an intent-only repo has none).
3. erosion "off", not report-only: no erosion binary is installed in /opt/lel.
4. 2 proposers + rebel (3), not 3 + rebel: what schedule.rs does. Rebel shares Qwen's weights.
5. Builder role posts claims only (design 600 s3); the toy gave its builder Evidence too.
6. Holdout candidates, the question claim and the choice of claims to build are steps in the script, not orch jobs.
7. Builders run one at a time (toy ran two at once), so the stop rules can be checked between them.
8. Runs as baileyrd in ~/run-1320 (as the toy did), not as orch-runner in /srv/lel/bbp (as the smoke run did).
9. No Survey lens (D302/D304 expect one; Factory has no survey prompt).
10. Script lives outside the repo until approved.
11. Stops are counted by the script: prices are zero. Shadow $ uses builder tokens at $4/$20 per MTok.
