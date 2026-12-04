# Forgejo pilot: scope (card #1672)

Design note only. It changes nothing on GitHub and moves no repository. Written
2026-12-02 for Nano, who reported (voice, 2026-12-02) that GitHub CI and the merge queue
on rusty_mill are slow in all three ways: queue wait, check time and conflict ejections.

## Recommendation in one paragraph

Pilot **Forgejo 15 LTS** on **BaileyAi** as a **shadow of rusty_mill**: GitHub stays the
canonical forge, Forgejo mirrors `main` and receives copies of open PR heads, and its own
Linux runners plus the **gitea-mq** merge queue run the same gate in parallel. After two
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

BaileyAi (Fedora, Strix Halo, ~30 GiB system RAM with the rest carved out as VRAM,
one 1.9 TB root with ~1.1 TB free on 2026-11-29). It already hosts Let Em Loose, the board
inbox and benchmark runs, so the forge and runners get a hard ceiling:

- Forgejo and its database in one rootless Podman pod: `MemoryMax=2G`.
- Runner in its own systemd slice: `MemoryMax=12G`, `CPUQuota=800%` (half the cores,
  assuming 16; confirm with `nproc`), **capacity 2 concurrent jobs**.
- Disk: build caches and runner work dirs capped at 200 GB under one directory, pruned
  nightly.
- The runner is stopped while a benchmark runs (the R3 rule: no other job alongside a
  measured run) and is never started by agents on its own.
- Reach: Tailscale only, no public port. Cloud Claude sessions cannot reach it, which is
  fine for a shadow.

**Capacity warning.** On 2026-10-27 rusty_mill used about 22,500 GitHub runner-minutes a
day. Two job slots cannot carry that, even with warm local caches. The pilot therefore
runs only the Linux gate jobs (plan, clippy, test shards, cargo-deny) and records how many
minutes they take on BaileyAi. Whether one host can ever carry the full load is an output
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
2. At that moment it pushes the same head SHA to Forgejo and enqueues it on the shadow
   queue, so arrival times and order match GitHub's.
3. It records every outcome on both sides: merged, ejected (with the failing job),
   withdrawn, superseded by a new head, or unfinished when the window closes. Nothing
   is dropped because it never merged.
4. A pair counts toward the comparison only when both sides tested the same PR, head and
   base SHA. Mismatched pairs are counted and reported, not compared.

The bridge never writes to GitHub and acts on nothing it learns from Forgejo.

### Credential boundary

PR code from the shadow queue runs on BaileyAi, so the runner gets nothing worth taking:

- Jobs run in a fresh rootless Podman container each (a `docker`-type runner label starts a new container per job), as a dedicated
  `forgejo-ci` user that has no GitHub credentials, no SSH keys and no tailnet login.
- No host paths are mounted except the build-cache volume, which holds no secrets.
- Job containers get no route to the tailnet or to other host services (Let Em Loose,
  the board inbox, Ollama); outbound is limited to the package registries the build
  needs.
- The bridge runs as its own user and holds the only GitHub credential: a fine-grained,
  read-only token scoped to rusty_mill. The queue's Forgejo write token lives only with
  the queue service. Neither is visible to jobs.

## Porting the workflows

Setup steps for BaileyAi: [forgejo-pilot-setup.md](forgejo-pilot-setup.md). Report: `.github/scripts/forgejo_pilot_compare.py` turns the two forges' queue records into the pass-mark table below.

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

**gitea-mq** (MIT, Go, "stable", most used of the three). It registers itself as a
required status check, tests each PR on `gitea-mq/<pr>` (batching with bisection optional)
and lands batches as merge commits, which matches the merge-commit rule. It needs
PostgreSQL, which runs in the same pod. Its Forgejo support is through Gitea 1.24
compatibility, so it is checked in week 1.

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
| BaileyAi impact | No Let Em Loose or benchmark run delayed; slice limits never hit OOM |
| Operations | Under 1 hour a week of upkeep; one Forgejo 15.0.x patch upgrade done |

Queue wait is measured from the shared GitHub enqueue, so the bridge's delay in copying an
attempt counts against Forgejo. Each forge's wait from its own enqueue is reported as a
diagnostic only. The pilot does not isolate host, runner and workflow differences: a
check-time gain shows the shadow setup as a whole is faster, not which part made it so.

**Stop gates.** The runner is stopped at once, and the pilot paused for Nano, if a Let Em
Loose or benchmark run is delayed, a slice hits OOM, the cache directory passes 200 GB, or
any write to GitHub from the pilot is seen.

## Rollback

Stop the pod and the runner slice and delete the runner registration. Nothing on GitHub
was changed, so there is nothing to restore. Disk is reclaimed by deleting the pilot
directory.

## Cost

About two days of agent work: Forgejo and runner setup (as numbered bash steps Nano runs
on BaileyAi), the bridge script, the workflow copy, and a daily comparison check.

## Decision for Nano

**Run the two-week shadow pilot of Forgejo 15 LTS on BaileyAi as described (Linux gate
only, GitHub stays canonical), or stop here?** Recommendation: run it. It answers the
speed question on real PRs at no risk to the current flow, and its numbers decide whether
any move is worth the cloud-agent and Windows blockers above.

**Decided 2026-12-02:** Nano chose "Run the shadow pilot" (decision card in the card #1672
project thread). That authorises the pilot as written here and nothing more: each setup
step is a numbered bash step Nano runs on BaileyAi himself, no GitHub setting changes, and
any widening (Windows runner, more job slots, writes to GitHub) goes back to him first.
