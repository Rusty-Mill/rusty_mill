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
show the queue wait and ejection behaviour Nano wants fixed. The shadow:

1. Forgejo pull-mirrors `Rusty-Mill/rusty_mill` `main`.
2. A bridge script (read-only GitHub token) copies each open PR head to the mirror as a
   branch and opens a matching Forgejo PR. It never writes to GitHub.
3. When a PR merges on GitHub, the bridge closes its Forgejo copy; the queue result there
   is recorded, not acted on.

## Porting the workflows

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

Measured over the same PRs on both forges for 14 days, against GitHub's figures for that
window:

| Measure | Pass |
|---|---|
| Queue wait (enqueue to merge-test start), p90 | ≤ 50% of GitHub's |
| Gate check time (Linux jobs), median | ≤ 70% of GitHub's |
| Conflict and flake ejections per merged PR | ≤ GitHub's |
| BaileyAi impact | No Let Em Loose or benchmark run delayed; slice limits never hit OOM |
| Operations | Under 1 hour a week of upkeep; one Forgejo 15.0.x patch upgrade done |

If check time passes but queue wait does not, the speed comes from the host, not the forge.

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
