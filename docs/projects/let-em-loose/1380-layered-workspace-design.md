# Layered project workspace: step design (#1380)

Let Em Loose, 2026-11-28. Status: **approved by Nano 2026-11-29 (D255).** Fills in `726-sandbox-design.md` §7, which
D180 approved. The one departure, the build cache, Nano settled as D256 (§5); two small deltas are
listed for the record (§9). Everything else is detail inside §7. Code also waits for #1318 (the launcher in use), so nothing here is built yet.

## 0. What it builds on

- **§7 / D180**: the `/srv/lel/<project>/` layout; builders get a clone with `objects/info/alternates`;
  critics get `views/<commit>` read-only; orch fetches outside any jail.
- **D101 / D182**: the shared `.git` and shared build cache holes. Agents never write anything shared;
  only orch's trusted build of `main` refreshes the shared cache.
- **D104 item 8**: no critic sessions yet. This design builds the critic view and its jail roots, and tests
  them, but launches no critic.
- **#1412** owns namespaces, overlay mounts and egress, and is ordered *after* this card (§10 of the
  umbrella). So this card ships the layout and isolation with what `lel-jail` has today (Landlock read and
  write roots), and #1412 swaps the session directory for an overlay upper layer without changing the layout.
- **Code on main (`1b7cec8c`)**: the #1318 builder makes a `git worktree add --detach` worktree of
  `--repo` (`builder/live.rs` `prepare`), gives the jail that worktree as its only write root, and stages
  the candidate outside the jail through the worktree's admin dir (`candidate_diff`, `sealed_git`). By
  default the repo is not a read root, so git does not work inside the worktree at all (its `.git` file
  points at an admin dir the agent cannot read). An operator who passes `--read <repo>` to fix that hands
  the agent the whole repo's `.git`, other worktrees' admin dirs included. That is the shared `.git` hole.
- **Host**: BaileyAi (D53/D131; #754 closed as superseded). Its free disk on `/srv` is not recorded
  anywhere I could find; §6 makes the budget a config value and a probe.

## 1. Layout

```
/srv/lel/<project>/
  base/objects.git/            bare mirror of --repo; orch-runner writes, agents read
  base/toolchain/              CARGO_HOME + rustup, read-only to agents
  base/target/                 orch's build of main: the shared build cache, read-only to agents (§5)
  layers/<name>@<digest>/      tool layers, read-only (#1381 fills it)
  views/<commit>/              read-only checkout, shared by critics
  sessions/<claim>/<n>/
    wt/                        the builder's clone: write root, cwd
    cache/target/              reflinked from base/target, CARGO_TARGET_DIR: write root
    seal.git/                  orch's git dir for the candidate diff: outside every root
    run/                       jail.json, status, logs (as today)
    state                      the session's reservation (§6.1), written only under `lock`
  lock                         flock for base refresh, reservations and GC
```

`<project>` may not be one of the names already under `/srv/lel/` (`bbp`, `work`, `orch-state`,
`slots`) or end in `.json`; the layout refuses them. One pure module, `orch_bbp::workspace` next to
`builder` (D257), owns this as typed paths: `Workspace::session(claim, n)`, `view(commit)`, and the two jail-root sets below. It does no
I/O; the git and filesystem calls stay in `builder/live.rs`'s adapter.

## 2. Base: who builds and refreshes it

- **orch, outside any jail, under `lock`.** On admission, orch checks that the session's base commit is in
  `objects.git` (`git cat-file -e <commit>^{commit}`); if not, it runs `git fetch <--repo> <commit>`.
  Nothing else writes the base, and no agent process ever holds the lock.
- **First creation** is `git clone --bare --no-local <--repo>`, so nothing hardlinks back into Nano's repo.
- **Never prune.** Builder clones borrow base objects through alternates, so a prune in the base could
  delete an object a live clone needs. The base gets `gc.pruneExpire=never` and
  `gc.auto=0`; orch runs `git repack -a -d --keep-unreachable` only from GC (§6.2), when no reservation exists.
- **Toolchain** is installed by Nano's host setup (ask-first host write), not by orch.

## 3. Builder clone and the candidate diff

```
git clone --shared --no-checkout base/objects.git sessions/<claim>/<n>/wt
git -C wt checkout --detach <commit>
git clone --bare --shared --no-checkout base/objects.git sessions/<claim>/<n>/seal.git
```

- `--shared` writes `objects/info/alternates` and copies no objects. The agent owns `wt/.git` completely:
  it can commit, branch, rebase. New objects land in `wt/.git/objects`, inside its write root.
- **The candidate diff ignores the agent's `.git`.** orch stages with `--git-dir seal.git --work-tree wt`,
  the same `sealed_git` path as today, with `seal.git` in place of the worktree admin dir. `seal.git` is
  outside every jail root, so the agent cannot change its config, hooks or index. Existing checks stay:
  no gitlinks in the base, no nested repository, `.lel/` excluded.
- **Witness.** The upper-layer diff of the done-when line is this staged diff, hashed. Under #1412 the
  overlay upper replaces `wt/` and the same diff is taken from the merged view.
- **Pushes** go through the gateway (§7 of the umbrella); the clone has no remote with credentials.

## 4. Jail roots (today's `jail.json`, no new fields)

| | read roots | write roots | cwd |
|---|---|---|---|
| builder | system roots, `base/objects.git`, `base/toolchain`, `base/<cache>`, its policy's `layers/*` | `sessions/<claim>/<n>/wt`, `.../cache` | `wt` |
| critic | system roots, `views/<commit>`, `base/toolchain`, `base/<cache>` | `sessions/<claim>/<n>/scratch` | `scratch` |

- No session's roots name `sessions/` itself, `seal.git`, `run/` or another session, so Landlock hides
  every other agent's work. The critic's cwd is a scratch dir because `jail.json` requires `cwd` inside a
  write root; the view path goes in its prompt. No `JailSpec` change.
- Same-uid caveat: in v0 agents run as the same user as orch (D161 `same_user`), so file modes protect nothing and Landlock is
  the boundary until #1412's mount namespace or `agent_user`.
- **Mount recipe for #1412** (recorded here so the layout fits it, built there): the builder's root
  becomes `overlay lowerdir=layers/…:views/<commit>, upperdir=sessions/<claim>/<n>/upper,
  workdir=…/work` mounted at the same `wt` path inside the jail's mount namespace; the base and cache
  directories are bind-mounted read-only. The view then holds the checkout once per commit and each
  session's upper holds only what it changed.

## 5. Build cache (D256)

**Settled 2026-11-28 (D256, Nano):** a reflink-seeded `target/` per session, not sccache. This replaces
umbrella §7's sccache lines ("builders read the shared cache and write to a per-session cache") and makes
its "reflink forks are a later optimisation" v1. D182's rule stands. Why sccache lost:

1. sccache does not cache incremental rustc builds (sccache README, Rust section), and dev builds are
   incremental by default, so a jailed builder would need `CARGO_INCREMENTAL=0`. (Our CI trial also saw
   0 of 22 requests cacheable, ADR-0009, but the cause was never found.)
2. Read-shared plus write-per-session needs sccache's multi-level chain (`SCCACHE_MULTILEVEL_CHAIN`,
   docs/MultiLevel.md, sccache 0.15+), whose levels are backend types (`disk`, `redis`, `s3`, …), with a
   read-only level set by `SCCACHE_LOCAL_RW_MODE=READ_ONLY`; docs/Local.md says local disk supports one
   sccache server at a time. So D182 with sccache needs a second backend on the host (redis or webdav)
   plus the sccache binary. To be rechecked against the version we would install.

**Chosen:** a reflink-seeded target dir. orch's trusted build of `main` keeps
`base/target/`; each builder session gets `cache/target` = `cp -a --reflink=always base/target`, set as
`CARGO_TARGET_DIR`. A reflink copy takes seconds (per-file metadata, no data copied) and costs disk only
for blocks the session changes, writes
are private (nothing shared is writable, D182's point), incremental builds keep working, and nothing new is
installed. It saves the third-party dependency builds; workspace crates likely rebuild once per session,
because the session's source path differs from the base build's. It needs `/srv` on btrfs or XFS with
reflink (Fedora's default is btrfs; Q70 checks the box). Without reflink, orch falls back to a cold
`cache/target` and logs it.

**Refresh command (Nano, 2026-12-11, the toy run showed nothing warmed `base/target`):**
`rusty_orch workspace refresh --workspace <root>/<project> --repo <repo> --commit <sha> -- <build command>...`.
It runs `ensure_commit` (so the base stays bound to `--repo`, S2), then `refresh_target`: the build runs in the
read-only view of `<sha>` with `CARGO_TARGET_DIR` set to a fresh staging dir, outside any jail, and the result
is swapped in as `base/target` under `lock` only if it succeeds. It is a separate operator command, not part of
admission, so no builder waits on a build and orch's launch path never runs repo build scripts. Run it after
merges from a timer or by hand, on a reviewed commit of the main branch only: the build runs the repo's build
scripts with orch's privileges. Until it has run, sessions start cold and log it.

## 6. Cleanup and disk budget

An empty cgroup does not tell a crash from a session still being prepared before launch or being
finalized after its agent exited, so GC never decides from the cgroup alone. It decides from a
reservation that the session holds from before its first file until after its witness is recorded.

### 6.1 Session reservation

`sessions/<claim>/<n>/state` is one small JSON record:
`{state, owner: {pid, start_ticks, boot_id}, commit, view, since_ms}`. It is created and changed only
while holding `lock`, each write an atomic rename, so GC (which holds `lock` for its whole pass) never
sees a half-made session or a half-written state.

| state | set when | GC |
|---|---|---|
| `reserved` | admission, under `lock`, **before** any file of the session exists (the session dir is created with `state` as its first file) | keeps |
| `running` | the jail is launched | keeps |
| `finalizing` | the agent's cgroup is empty; orch is taking the diff, posting the candidate, hashing the witness | keeps |
| `finished` | the witness digest and candidate (or "no candidate") are recorded in orch's builder session row | collects |

- **Owner** is the orch process that reserved the session: its pid, its start time from
  `/proc/<pid>/stat` field 22 and the kernel `boot_id`, so a reused pid or a reboot never passes for the
  owner. Admission, the builder's normal path and GC are the only writers.
- **Stale** means the owner is gone (no process with that pid and start time on this boot) **and** the
  session's cgroup is empty or was never created. A session that is not stale is kept, whatever its state.
- **Recoverably stale** means stale **and** orch's builder session row for `(claim, n)` is ended (or
  never saved, for a session still `reserved`). GC collects those. A stale session whose row is not ended
  (the owner died mid-run or mid-finalizing) is kept and listed in GC's report, because its diff may be
  the only copy of the work; recovering or discarding it is a separate, explicit act.
- **Normal end:** the owner sets `finished` and deletes the session dir itself; GC is the fallback.

### 6.2 GC and the shared parts

`rusty_orch workspace gc`, run by hand or at the start of each builder admission (a systemd timer would
be a host write, ask-first), takes `lock` and, in one pass:

1. collects sessions that are `finished` or recoverably stale, and reports the rest;
2. collects a view only when no remaining reservation names its commit and it has been unused for 24 h
   (D259); admission records `view` in the reservation before it creates or reuses the view;
3. repacks the base (§2) only when no reservation exists at all. Base refresh also takes `lock`, so a
   fetch never runs under a repack.

The lock is held only for these quick metadata steps and the deletes; preparing files, running the agent
and finalizing happen outside it, protected by the reservation.
- **Budget:** a per-project config `free_floor_bytes`. Admission refuses a new session when the
  filesystem's free space is under the floor (`statvfs`), and the refusal is a session error, not a crash.
  Provisional default 40 GiB (D258), to be checked against BaileyAi's real free space (Q70).
- **Drift noted:** umbrella §7 says `limits.file_bytes` caps an upper layer. It is `RLIMIT_FSIZE`, a
  per-file cap. A hard per-session total needs a quota (btrfs qgroup, or the overlay upper on a sized
  filesystem) and belongs with #1412. This card has the free-space floor only.

## 7. Slices (stacked, each with its own tests; no paid calls)

1. **S1 layout + base.** The typed layout, base create/fetch under the lock, `gc.pruneExpire=never`.
   Tests: fetch is idempotent; a second process waits on the lock; paths refuse `..` and absolute parts.
2. **S2 builder clone.** `prepare` switches from `add_detached` to the alternates clone and `seal.git`;
   jail roots per §4. Tests: real `lel-jail` (Linux, skipped where Landlock is absent, like orch-jail's):
   the agent cannot write into `base/`, cannot list or read another session, can `git commit` in its own
   clone; `cargo build` runs with the read-only `CARGO_HOME` (cargo takes a package-cache lock there, so
   this may need a read-only registry plus a session-local home); two concurrent toy sessions on one base produce two separate staged diffs.
3. **S3 critic view.** `views/<commit>` and the critic's jail file. Tests: a write anywhere in the view
   fails; nothing launches a critic (D104 item 8).
4. **S4 build cache** (D256): orch's trusted `base/target` build, the per-session reflink copy, the cold
   fallback. Tests: the session's writes never reach `base/target`; a non-reflink filesystem gives a
   cold, logged start, not a full copy.
5. **S5 cleanup + budget.** The reservation (§6.1), `workspace gc`, the admission floor. Offline,
   deterministic tests (temp dirs, a fake cgroup dir and an injected process table, no jail):
   - **GC during preparation:** a session `reserved` by a live owner with half its files made, no
     cgroup yet; GC keeps it and the owner finishes preparing.
   - **GC after child exit, before finalization:** a session `finalizing` by a live owner, cgroup empty,
     no witness recorded; GC keeps it and the owner finishes.
   - a stale session whose row is ended is collected; one whose row is not ended is kept and reported;
     a reused pid with another start time counts as gone;
   - the base is not repacked while any reservation exists; a view named by a reservation is kept past
     24 h; admission under the floor is refused.

Done-when witness (card): S2's concurrent-session test plus, on BaileyAi, two toy sessions run by the
#1318 toy script against one base, with their two diff digests compared.

## 8. Ask first (not approved by approving this design)

- **Host writes on BaileyAi:** creating `/srv/lel/<project>/`, the toolchain install, and a
  check that `/srv` supports reflink. A paste-ready prompt goes to project files when it is time.
- **Public surface:** new orch verb `workspace gc`, builder flag `--workspace <dir>` and config field
  `free_floor_bytes` (additive);
  `--repo` keeps working as the fetch source. No `jail.json`, BBP or Mill Board change.
- **Dependencies:** none (git CLI and `cp --reflink` only).

## 9. Deltas and settled points

- **Note: scope split with #1412.** This card isolates with Landlock roots on a plain session directory
  and records the overlay recipe; #1412 builds the overlay. The card prompt asks for the recipe here, but
  the approved umbrella already puts overlay mounts and the `mounts` field in #1412 (§9.2, §10, §11), so
  the expert answered it (D180); no question for Nano.
- **Delta: critic scratch dir (D260).** Umbrella §7 gives critics "no upper layer". They get a small
  writable `scratch/` as cwd because `jail.json` requires one; the view itself stays read-only.
- **Delta: build cache (D256, settled).** Reflink-seeded `target/` per session, chosen by Nano
  2026-11-28. Rejected: sccache per D182 with `CARGO_INCREMENTAL=0`, a redis/webdav level and an install;
  no shared cache in v1. Amends D182's mechanism and umbrella §7; still depends on Q70 for the filesystem.
- **Approved (D255):** Nano approved this design as written on 2026-11-29 (D25 delta under D180). Approval
  clears no §8 ask-first item, and nothing is built before #1318's toy run.
