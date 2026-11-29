# #1319 Generate the synthetic test tree on BaileyAi

Slice 3 of [the design](1319-synthetic-tree-design.md). The work is a committed script,
`1319-generate-tree.sh`, so nothing gets pasted into a terminal except the one command below. It builds
`lel-treegen` from merged `main`, records BaileyAi's hardware facts, then plans, writes and verifies the
tree from seed 1319. It makes the 1/10 slice (50 GB) and the one full calibration tree (500 GB) that
D246 calls for. The manifest digests go on #600. The measurement protocol stays in the design (section 5).

## Before you start (Nano)
- **A clean checkout of `main`** that includes `lel_treegen` slices 1 and 2 (#1971, #1972).
- **A directory on the data disk** with about 670 GB free: 605 GB for the full tree, 61 GB for the slice.
  Each is the tree, a 10% reserve for the later delta, and a 10% margin. The script refuses to start with
  less, and checks again against the plans' actual bytes before it writes any tree. For the slice alone,
  run with `LEL_SCALES=0.1`, which needs 61 GB.
  `LEL_SCALES` accepts only `0.1` and `1.0`, each at most once.
- **No sudo.** The script writes only new directories, `DATA/lel-1319/` and `~/lel-1319/`, and refuses
  to touch anything that already exists or is a link. It never deletes.
- **Its pre-flight is read-only.** It doesn't fetch, so pull first, as the command below does. To run the
  pre-flight alone and write nothing, prefix the command with `LEL_CHECK_ONLY=1`.

## Run (on BaileyAi, as your user)
```bash
cd ~/rusty_mill && git switch main && git pull --ff-only
tmux new -s tree 'bash docs/projects/let-em-loose/1319-generate-tree.sh /path/on/the/data/disk; exec bash'
```
Replace `/path/on/the/data/disk` with a directory on the data disk. The full tree takes about 20 minutes
to write at 500 MB/s, and about as long again to verify.

## Or hand it to Claude Code on BaileyAi
Paste this into a Claude Code session started in `~/rusty_mill`:

> Run Let Em Loose #1319 slice 3. Read `docs/projects/let-em-loose/1319-generate-tree.md` and
> `1319-generate-tree.sh`. Make sure the checkout is clean, on `main` and up to date. Then find the data
> disk: the largest non-root mount with at least 670 GB free. Show me that mount and wait for my yes
> before writing anything. Run the script inside tmux on a new directory there, for example
> `<mount>/lel`. Don't change the script, and don't delete or move any existing file. If it stops,
> show me the STOP line and wait. When it's done, show me the report file it names, in full.

## What it records
`~/lel-1319/report-<UTC>.txt` holds aggregates only (D243):
- commit, kernel, OS, CPU model and threads, RAM;
- the data mount's filesystem, disk model, and only the mount options that change I/O (`noatime`, `discard`, `compress=`…). The mount path is shown on the terminal and kept out of the report, which names the mount by role;
- free space before and after;
- for each scale: entry, group and byte counts, `manifest.sha256`, the profile identity (source and
  sha256), and the plan, write and verify times.

The verify times are information only, because they're taken with a warm page cache.

## Afterwards
- Send Claude the report. The digests and hardware facts go on #600 and #1319.
- Keep both trees and their manifests in place. The `perf` runs (section 5) use them: the slice for every
  run, the full tree once to check that linear scaling holds.
- The delta has **not** been applied. The protocol applies it with `lel-treegen delta` only after a
  complete first scan.

## Result
Run on BaileyAi (host `ai`) on 2026-11-29, report taken at 18:31Z, from commit `46c285f9be73`. The
digests and hardware facts are also on #1319 and #600.

**Reference hardware (D246)**
- CPU: AMD Ryzen AI Max+ 395 w/ Radeon 8060S, 32 threads.
- RAM: 33,252,855,808 bytes (31 GiB).
- OS: Fedora Linux 44 (Server Edition), kernel 7.3.6-200.fc44.x86_64.
- Data disk: xfs on the LVM root volume, on one NVMe SSD: KINGSTON OM8PGP42048N-A0, 1.9T,
  non-rotational (`nvme0n1`, partition 3). The only I/O option is `relatime`. The report left the
  model blank because the LVM volume has no model of its own; Nano read it with `lsblk -s` on
  2026-11-29. The script now looks up the physical disk under the mount, and reports `unknown` for
  any fact lsblk can't give.
- Free space: 1,139,785,269,248 bytes before and 586,380,484,608 after. That is 553,404,784,640 bytes
  used against 552,975,188,401 planned, so filesystem overhead was about 0.4 GB.

**Trees** (seed 1319, `profile_source: default`, profile sha256
`29f6a561a1d15847d6c6d49eeedd6271af78ae2f1634fb0b4bb74fb119a67a41`)

| Tree | Entries | Duplicate groups | Bytes | `manifest.sha256` | Write | Verify |
|---|---:|---:|---:|---|---:|---:|
| `seed1319-scale0.1` | 8,129 | 896 | 50,289,832,988 | `7522db88d852039629593a773a10a025c659aa8e6b15d25c94820d77fb8eeb7c` | 145 s | 66 s |
| `seed1319-scale1.0` | 78,377 | 8,902 | 502,685,355,413 | `4bb65c3775c0f7983e860ffd9f7260d55192d83e166bd4076b6144a3d22f2219` | 4,080 s | 996 s |

Plan time rounded to 0 s for both. Verify ran with a warm page cache, so its times are information
only. Write times are generation cost, not a `perf` measurement. The full tree wrote at about
123 MB/s and the slice at about 347 MB/s. Both trees are larger than the 31 GiB of RAM, and one write
per size does not isolate why the rates differ, so no cause is claimed. The delta has not been applied, and both trees and their manifests stay in place for
the `perf` runs.
