# Forgejo pilot: scope (card #1672)

Design note only. It changes nothing on GitHub and moves no repository. Written
2026-12-02 for Nano; host moved from BaileyAi to Hive on 2026-12-04 (card #1681, see
"Decided" at the end), who reported (voice, 2026-12-02) that GitHub CI and the merge queue
on rusty_mill are slow in all three ways: queue wait, check time and conflict ejections.

## Recommendation in one paragraph

Pilot **Forgejo 15 LTS** on **Hive** as a **shadow of rusty_mill**: GitHub stays the
canonical forge, Forgejo mirrors `main` and receives copies of open PR heads, and its own
Linux runners (two) plus the **gitea-mq** merge queue run the same gate in parallel. After two
weeks we compare queue wait, check time and ejections on the same PRs. Nothing that agents,
Dottius or the board depend on changes during the pilot, so rollback is switching it off.

## Facts checked (2026-12-02)

| Fact | Source |
|---|---|
| Forgejo 17.0 released 2026-10-15, supported to 2027-01-28; 18.0 due 2027-01-14 | [v17 release](https://forgejo.org/2026-10-release-v17-0/) |
| Forgejo 15.0 is LTS, released 2026-04-16, supported to 2027-07-15; latest patch 15.0.12 (2026-11-18) | [15.x releases](https://forgejo.org/releases/15.x/) |
| v15 Actions: ephemeral runners, OIDC, reusable workflows expanded into jobs | [v15 release](https://forgejo.org/2026-04-release-v15-0/) |
| No native merge queue and no `merge_group` event in Forgejo (none documented) | release pages above; [shunt](https://github.com/rbtr/shunt) relies on Forgejo auto-merge instead |
| Forgejo is GPL-3.0, run by the non-profit Codeberg e.V.; Gitea is MIT, run by CommitGo Inc. with paid enterprise and Gitea Cloud | [third-party comparison](https://www.bitdoze.com/forgejo-vs-gitea-self-hosted/), 2026-11-20 |
| Forgejo resolves `uses: actions/checkout@vN` from its own action mirror; github.com-only actions need a full URL | same comparison (third-party) |
| Forgejo status contexts read `<workflow> / <job> (push)` | [murasame](https://github.com/paper-19/murasame) README |

**Not verified:** whether `forgejo-runner` runs jobs on a Windows host. No page checked
says so. Treat Windows CI as staying on GitHub until proven (see "Windows" below).

## Forgejo or Gitea

**Forgejo.** Both run GitHub-style workflows with small edits, so Actions compatibility
does not separate them. Forgejo has a published LTS line (15, to July 2027) and no paid
tier, so no feature we come to rely on can move behind a licence. Gitea is a reasonable
choice too; its runner tracks GitHub behaviour slightly more closely, which matters less
here than an LTS we can stay on for the pilot.

Use **15 LTS**, not 17: 17 is supported only until 2027-01-28, which would force an
upgrade mid-evaluation. Pin `forgejo-runner` to a major (13), never `latest`.

## Host and resource limits

Hive (Minisforum X1 Pro, Fedora Server 45, headless, 64 GB RAM; about 12 cores and 24
threads, to confirm with `nproc`). It is the general container host and also Nano's dev
host, so the forge and runners get a hard ceiling and the rest stays his. BaileyAi stays
local-models only. `nproc` is 24. The 1 TB NVMe was installed with a 15 GB root (7.7 GB
free on 2026-12-04) and 936 GB unallocated, so the pilot gets its own 400 GB volume and
root is grown to 100 GB (setup step 1).

- Forgejo and PostgreSQL as rootless Quadlets in one pod run by the `forgejo` user, each
  container `--memory=1g`, so 2 GB for the pod. They come back after a reboot.
- Two runners, each in its own transient systemd unit: `MemoryMax=10G`,
  `CPUQuota=500%` (about 40% of 24 threads together), **capacity 1 job each**. Together
  that is 22 of 64 GB and 2 job slots.
- Disk: a separate 400 GB `pilot` volume at `/srv/forgejo-pilot` holds the service users'
  homes (images, Quadlet volumes) and the build cache, so the pilot cannot fill Hive's
  root. Caches and runner work dirs are capped at 200 GB under `/srv/forgejo-pilot/cache`,
  pruned nightly.
- The runners are never started by agents on their own, and stay off after a reboot until
  Nano starts them.
- Reach: Forgejo listens on loopback and on Hive's reserved LAN address
  (`192.168.10.174:3000`), which is also its base URL because job containers must reach it
  for checkout. Hive's firewall stays closed to the LAN, so only Hive itself (and an SSH
  tunnel from Nano's PC) can open it. Hive is not on the tailnet. No public port. Cloud
  Claude sessions cannot reach it, which is fine for a shadow.

**Capacity warning.** On 2026-10-27 rusty_mill used about 22,500 GitHub runner-minutes a
day. Two job slots cannot carry that, even with warm local caches. The pilot therefore
runs only the Linux gate jobs (plan, clippy, test shards, cargo-deny) and records how many
minutes they take on Hive. Whether one host can ever carry the full load is an output
of the pilot, not an assumption.

## Pilot repository

**rusty_mill itself, as a shadow mirror**, not a smaller repo. A small repo would not
show the queue wait and ejection behaviour Nano wants fixed.

### Refs: canonical and shadow kept apart

- `github/main` is a read-only mirror of GitHub `main`. Nothing on Forgejo writes to it.
- `shadow/main` is the shadow queue's target. It is disposable: whenever GitHub `main`
  moves, the bridge resets `shadow/main` to the new `github/main`, so a PR that landed
  on Forgejo but not yet on GitHub never leaks into later shadow entries.
- Every shadow queue run records its base SHA, the PR head SHA and the resulting tree.

### Cohort: the same queue arrivals on both forges

The unit of comparison is one **enqueue attempt**, not an open PR. The bridge gives each
GitHub enqueue an attempt id, and the shadow attempt it starts carries the same id, so a
PR that re-enters the queue on the same head is a new pair. Drafts and PRs that never enter GitHub's queue are not copied.

1. The bridge polls GitHub's merge queue (read-only API) and sees each enqueue event.
2. **Provenance gate, before anything is pushed (a prerequisite, not yet implemented).** The
   runners execute PR code, so only a trusted PR may be copied: its head branch is in `rusty_mill` itself (not a fork) **and** its
   author is on the trusted list. The list (Nano, `dottiusmaximus`, his agents' GitHub Apps)
   lives in a file in the bridge user's home on Hive, never in the repository, so the PR
   under test cannot edit it. Every check reads GitHub's own fields for the exact queued
   head SHA; a missing author or fork flag is **unverifiable** and fails closed. A new head SHA is a new attempt and is
   checked again. An API error stops the pass and is retried, never treated as a pass.
3. A trusted entry is pushed to Forgejo at that moment and enqueued on the shadow queue,
   so arrival times and order match GitHub's.
4. It records every outcome on both sides: merged, ejected (with the failing job),
   withdrawn, superseded by a new head, or unfinished when the window closes. Nothing
   is dropped because it never merged.
5. A pair counts toward the comparison only when both sides tested the same PR, head and
   base SHA. Mismatched pairs are counted and reported, not compared.

**Pilot status: blocked on two prerequisites.** The rule above is a requirement, not a
deployed gate, and the runbook cannot be executed as written until both land:

- [PR #2110](https://github.com/Rusty-Mill/rusty_mill/pull/2110), the bridge, is merged and
  verifies same-repository and trusted-author against the exact queued head SHA, failing
  closed on untrusted or unverifiable input, missing fields and API errors. Its open review
  findings (publication destination confinement, recovery of an already-created shadow PR,
  refreshing the mirrored `main` on its own) are part of that.
- [PR #2133](https://github.com/Rusty-Mill/rusty_mill/pull/2133), the reporting follow-up, lets
  `forgejo_pilot_compare.py` accept `excluded` records and keep their reasons. Until it lands,
  the comparator still rejects these records.

Until both are merged, no bridge is installed on Hive, no timer runs and no PR is enqueued.

**Excluded and unverifiable entries (accounting pending the reporting change).** When the
gate exists, an untrusted or unverifiable enqueue is never copied and never runs on Hive.
It still gets an attempt record (outcome `excluded`, with a
reason: `fork`, `author`, or `unverifiable`) and stays in GitHub's attempts, so it counts
against the 80% pairing coverage below, and the report lists exclusions by reason. If
exclusions leave coverage under 80% the pilot reports NO DATA, not a pass. The container
isolation holds only while this gate holds; runners for an unrestricted cohort need the VM
first (see Runner isolation).

The bridge never writes to GitHub and acts on nothing it learns from Forgejo.

### Runner isolation

Hive holds Nano's own agent sign-ins and tokens, and the runners execute PR code, so the
runners are isolated from his user and toolchain.

**Decided 2026-12-04 (Nano, after asking how removable it is): a dedicated user with
rootless Podman, not a VM.** Reasons: this is a shadow of Nano's own repository for 14 days
with nothing worth taking on the runner; the credential boundary below is what protects
Hive, and it works the same in a VM; it is about 18 setup steps against roughly 8 more for
a VM plus a guest image to patch (the container route still needs the network guard
below, which a VM would need in some form too); and it leaves Hive in one piece when removed (three
service users, one volume, one binary, one guard unit).

**Move to a VM instead if** the runners ever run PRs from outside Nano's own agents (the
provenance gate in the cohort procedure is what prevents that once implemented; until
then the pilot does not run), hold
any secret, or a job is seen escaping its container. Only the runner section of the setup
changes; the Forgejo server and its data stay.

### Credential boundary

PR code from the shadow queue runs on Hive, so the runner gets nothing worth taking:

- Jobs run in a fresh rootless Podman container each (a `docker`-type runner label starts a new container per job), as a dedicated
  `forgejo-ci` user that has no GitHub credentials, no SSH keys and no tailnet login, and
  no access to Nano's home.
- No host paths are mounted into jobs (`valid_volumes` is empty). The Podman socket the
  runners use is `forgejo-ci`'s own and is never mounted into a job.
- Job containers reach the internet and Forgejo on port 3000, and nothing else local. An
  `nft` rule (`fp-guard.service`) drops `forgejo-ci`'s traffic to loopback and private
  ranges, which covers the LAN, other host services and `tailscale0` should Hive join the
  tailnet; the local DNS stub stays reachable. Verified on Hive 2026-12-04 in the runner's
  per-job bridge-network mode: the home router timed out, Forgejo and the internet
  answered. Rootless `pasta` would otherwise copy Hive's LAN address onto each container,
  so jobs get a private address of their own to reach Forgejo at Hive's. Jobs are IPv4
  only, which the rules cover. Without this guard a job could reach everything on the
  home network (a test on 2026-12-04 reached the router).
- Runner config keeps `container.valid_volumes` empty, `privileged: false` and
  `container.docker_host: "-"`. Setting `docker_host` to the Podman socket would mount it
  into every job, so the runner finds the daemon through `DOCKER_HOST` in its own unit
  instead.
- The bridge runs as its own user and holds the only GitHub credential: a fine-grained,
  read-only token scoped to rusty_mill. The queue's Forgejo write token lives only with
  the queue service. Neither is visible to jobs.

## Porting the workflows

Setup steps for Hive: [forgejo-pilot-setup.md](forgejo-pilot-setup.md). Report: `.github/scripts/forgejo_pilot_compare.py` turns the two forges' queue records into the pass-mark table below.

`ci.yml` is 2,198 lines and already self-contained (local actions, pinned SHAs). Expected
edits, all on a pilot copy under `.forgejo/workflows/`, never in `.github/`:

- `runs-on: ubuntu-latest` → the runner label; Windows and macOS legs dropped.
- `merge_group` triggers → `push` on the merge-queue branches (`gitea-mq/**`), and
  `ci_plan.py` told to treat those as merge-group runs.
- `Swatinem/rust-cache` and `actions/upload-artifact` checked on Forgejo first; if they
  fail, a local `CARGO_TARGET_DIR` plus sccache on the host replaces them, which is
  likely faster anyway.
- `merge-queue-reaper.yml`, `dottius-queue-pilot.yml`, `claude.yml`, `codex.yml`,
  `review-router.yml` are GitHub-specific and are not ported.

## Merge queue

**gitea-mq** (MIT, Go, PostgreSQL, container image `ghcr.io/mic92/gitea-mq`). Findings from
its published docs, 2026-12-06; none of it is tested on Forgejo 15 yet:

- **Forgejo support is inferred.** The docs list Gitea 1.22 or later and say a Forgejo release
  based on Gitea 1.24 or later gets CI results by commit-status webhook; they name no tested
  Forgejo version. Sources disagree on maturity ("stable" on the repo page, v0.2.0 on
  pkg.go.dev), so pin the image by digest.
- **Enqueue** is the forge's "merge when checks succeed" or a label (default `merge-queue`).
  There are no commands. The bridge therefore has to enqueue each shadow PR itself. Labelling
  needs an issue-scoped token; the bridge's token is `write:repository` only. Use a separate
  `write:issue` token file for this one call so the repository token never widens.
- **Testing** happens on `gitea-mq/<pr>` (a merge of the PR into the target). The ported
  workflow must trigger on `gitea-mq/**` and on `shadow/main`, and report a commit status
  that matches the required check; Forgejo names statuses `<workflow> / <job> (<event>)`,
  not `required-gate`, so the exact context goes in `GITEA_MQ_REQUIRED_CHECKS`.
- **Landing** a green PR completes the merge into `shadow/main` as a merge commit. The bridge
  force-resets `shadow/main` whenever GitHub `main` moves. A reset during a queue run is an
  unresolved race, not a harmless one: it can strand a half-landed PR or test a stale target.
  The spike must show how gitea-mq behaves before the pilot relies on it.
- **Order and timing** are the bridge's poll order and time, up to a minute after GitHub's.
  Record GitHub's `enqueuedAt` beside it; do not claim equal arrival times.
- **Defaults to keep:** `GITEA_MQ_BATCH_MAX=1` (no batching; batching needs the token user on
  the push whitelist and bisects on red), check timeout 1 h, and no issue-dependency use.
- **Placement:** one container in the existing pod's network, its own database and role in the
  same PostgreSQL, token for a dedicated `shadow-queue` Forgejo user with `repository` and
  `issue` scopes. The image comes from `ghcr.io`, which the pod's egress rules must allow.

**Auto-setup changes the forge.** On startup gitea-mq configures every repository it manages.
On Gitea it adds `gitea-mq` as a required status check to all existing branch protection rules
and creates a webhook. On GitHub it enables auto-merge and creates a ruleset. Repositories come
from `GITEA_MQ_REPOS`, from topic discovery (`GITEA_MQ_TOPIC`) and from GitHub App
installations. So discovery and auto-setup must only ever reach the disposable scratch repo:
list it alone, set no topic, and configure no GitHub App. They must never touch the real
mirror or GitHub.

Spike (next, needs Nano's approval): scratch-only. Run it against a disposable scratch repo,
not `rusty-mill/rusty_mill` or its mirror, and check that the status webhook arrives on Forgejo 15, that the
label enqueues, that a push to `gitea-mq/<pr>` starts a Forgejo Actions run, that the required
context matches, that a red run withdraws the PR, and that a force-reset of the target during
a run is handled. This docs change authorizes nothing: no credentials, no branch protection
changes and no spike run. Sources: [gitea-mq README, Auto-setup](https://github.com/Mic92/gitea-mq#auto-setup), [gitea-mq on pkg.go.dev](https://pkg.go.dev/github.com/Mic92/gitea-mq),
[gitea-mq wiki](https://github.com/Mic92/gitea-mq/wiki).

Fallback: **shunt** (MIT, Go, validated end to end on Forgejo 15, merge style defaults to
`merge`), described by its author as "functional but young". **murasame** (six commits)
is too new.

## GitHub dependencies

During the shadow pilot nothing below changes; they are what a real move would have to
replace or bridge.

| Dependency | Today | If rusty_mill moved |
|---|---|---|
| Agent identities | Eight GitHub Apps (2026-11-15); cloud Claude acts as `baileyrd` | One Forgejo bot account per agent family with scoped tokens |
| Main ruleset 24802062 | PR + `required-gate` + merge queue, merge commit | Forgejo branch protection + gitea-mq required check |
| Dottius account | `dottiusmaximus` reviews and queues | A Forgejo account for Dottius and a port of its queue tooling |
| Card #24 (G1) | Ruleset change accepted 2026-11-30, not applied | Re-specified for Forgejo protection rules |
| Mill Board evidence | `card_evidence` links github.com PRs | Accept Forgejo PR URLs |
| PR watch | Claude sessions subscribe to GitHub PR events | No equivalent; would need Forgejo webhooks into the board |
| Claude cloud sessions | Clone, push and `gh` through GitHub only | **Blocker:** no Forgejo host reachable from the cloud proxy today |
| Windows CI | `windows-latest` legs (rusty_term, conhost) | A Windows runner on Nano's machine if `forgejo-runner` supports it, else keep GitHub for Windows |

The last two are the hard ones. Cloud agents do most of the work, and they can only reach
GitHub; a real move would need a reachable Forgejo endpoint and cloud-environment support
for it before anything else.

## Pass marks

Measured over the paired queue entries above for 14 days. The shadow runs Linux only, so
GitHub is measured the same way for the comparison:

- GitHub's figures for the thresholds use only its Linux gate jobs: Linux check time, and
  ejections caused by a Linux job. Ejections caused by Windows or macOS jobs are excluded.
- The shadow uses the same `ci_plan.py` rules, including its reuse of an earlier green
  Linux run. Check time compares only entries where Linux actually ran on both sides.
- GitHub's full queue figures (all platforms) are reported next to them for context. The
  pilot cannot claim a full-queue improvement from Linux-only numbers.

Coverage gates, so pending or unstarted work cannot drop out of a timing mark: at least
80% of GitHub's attempts must be paired, and each mark must use at least 30 pairs and 80% of
its eligible pairs, or it reports NO DATA instead of PASS. Ejections count only pairs that
reached a final outcome on both sides.

| Measure (matched Linux, paired attempts) | Pass |
|---|---|
| End-to-end queue wait (GitHub enqueue to first merge test on each forge), p90 | ≤ 50% of GitHub's |
| Gate check time, median | ≤ 70% of GitHub's |
| Linux-caused conflict and flake ejections per entry | ≤ GitHub's |
| Hive impact | Nano's own work and Hive's other services never starved; limits never hit OOM |
| Operations | Under 1 hour a week of upkeep; one Forgejo 15.0.x patch upgrade done |

Queue wait is measured from the shared GitHub enqueue, so the bridge's delay in copying an
attempt counts against Forgejo. Each forge's wait from its own enqueue is reported as a
diagnostic only. The pilot does not isolate host, runner and workflow differences: a
check-time gain shows the shadow setup as a whole is faster, not which part made it so.

**Stop gates.** The runners are stopped at once, and the pilot paused for Nano, if his own
work or another Hive service is slowed by them, a job is seen reaching the LAN, a slice hits OOM, the cache directory passes 200 GB, or
any write to GitHub from the pilot is seen.

## Rollback

Stop the runners, delete the three service users, the binary and the pilot volume (a few
commands, in the setup page). Everything the pilot adds to Hive lives under those users, so nothing
else needs restoring. Nothing on GitHub was changed.

## Cost

About two days of agent work: Forgejo and runner setup (as numbered bash steps Nano runs
on Hive), the bridge script, the workflow copy, and a daily comparison check.

## Decision for Nano

**Run the two-week shadow pilot of Forgejo 15 LTS on Hive as described (Linux gate
only, GitHub stays canonical), or stop here?** Recommendation: run it. It answers the
speed question on real PRs at no risk to the current flow, and its numbers decide whether
any move is worth the cloud-agent and Windows blockers above.

**Decided 2026-12-02:** Nano chose "Run the shadow pilot" (decision card in the card #1672
project thread). That authorises the pilot as written here and nothing more: each setup
step is a numbered bash step Nano runs on Hive himself, no GitHub setting changes, and
any widening (Windows runner, more job slots, writes to GitHub) goes back to him first.

**Amended 2026-12-04 (Nano, voice; card #1681):** the host is Hive, not BaileyAi, because
BaileyAi stays local-models only and Hive is the general container host. The server is a
rootless Quadlet from the official image with its own data volume. There are two runners
(not one runner with two slots), isolated by a dedicated user and rootless Podman (see
"Runner isolation"). Same authority limits as above.
