# Paged records: gate baselines (PAGED-G1 to G4)

The map-layout numbers that phase 3's segment store is compared against
(`STORAGE-PAGED-RECORDS-DESIGN.md` §12, ADR-0139). Phase 3 adds a `segments`
column to the same harness and records its numbers beside these.

"No slower" means the median of 5 runs is at most 5% slower. The baseline is
`main` at phase 3's merge base, so the reference table below is re-run there
before phase 3 merges.

## Status

**The reference machine is serv** (owner decision, 2026-11-29, project
thread). The read gate (G2) drops the page cache with
`posix_fadvise(DONTNEED)` and the RAM gate (G4) is defined on Linux RSS, so
the reference run belongs on Linux with a real disk, and phase 3's segment
numbers are measured on the same machine.

**The reference numbers are not recorded yet.** The table at the end holds
smoke numbers from a Windows workstation. They show that the harness works,
and they are not the gate reference.

## Harness

| Gate | What | Where |
|---|---|---|
| G1 writes | insert, replace, delete (`n / 2`), get and reopen, map vs SQLite, at `sync`, `group` and `no-sync` | `crates/libs/storage/rusty_multimodal_db_engine/benches/vs_sqlite.rs` |
| G2 reads | `get` over 1 KiB bodies, page cache dropped before each round; SQLite is the comparator, the map row is a reference only | `.../benches/paged_gates.rs` (`g2`) |
| G3 open | clean open of a `rusty_tick`-shaped stack (core + two `Ordered`) | `.../benches/paged_gates.rs` (`g3`) |
| G3 open | clean open of the server `Memory` stack plus a full-text index over content and tags (the remind-me shape) | `crates/apps/rusty_multimodal_db/examples/paged_gate_memory_open.rs` |
| G4 RAM | RSS after opening 1 KiB bodies with two indexes (equality + `Ordered`), measured in a fresh child process | `.../benches/paged_gates.rs` (`g4`) |

The store kind is a parameter in each (`StoreKind` in the benches, `open_map`
in the example), so phase 3 adds the segment variant without rewriting them.
None of them runs in CI: the gate sizes take hours at `sync`.

The harness needs no new dependency: page-cache eviction calls
`posix_fadvise` from the C library the binary already links, and RSS comes
from `/proc/self/status` (Linux) or `K32GetProcessMemoryInfo` (Windows).
Elsewhere G2 rounds are reported as warm and G4 as unavailable.

## Running the reference baseline

On serv, from a checkout of this branch (or `main` once it merges), with
`PAGED_BENCH_DIR` on a real disk (not tmpfs). Run it in `tmux` or under
`nohup`: G1 at a million records takes hours. Each command appends to
`gates-run.txt`, which is what gets pasted below:

```sh
export PAGED_BENCH_DIR=/path/on/real/disk
# G1: about 1,000,000 fsyncs per store at `sync`, so expect hours.
VS_SQLITE_SIZES=10000,100000,1000000 VS_SQLITE_RUNS=5 \
  cargo bench -p rusty_multimodal_db_engine --bench vs_sqlite 2>&1 | tee -a gates-run.txt
# G2: pick PAGED_G2_RECORDS so 1 KiB x records exceeds RAM (SQLite only;
# the map layout cannot hold a working set larger than RAM).
PAGED_GATES=g2 PAGED_G2_STORES=sqlite PAGED_G2_RECORDS=<n> PAGED_G2_GETS=10000 PAGED_RUNS=5 \
  cargo bench -p rusty_multimodal_db_engine --bench paged_gates 2>&1 | tee -a gates-run.txt
# G3 and G4.
PAGED_GATES=g3,g4 PAGED_G3_SIZES=15000,1000000 PAGED_G4_RECORDS=1000000 PAGED_RUNS=5 \
  cargo bench -p rusty_multimodal_db_engine --bench paged_gates 2>&1 | tee -a gates-run.txt
PAGED_G3_SIZES=15000,1000000 PAGED_RUNS=5 \
  cargo run --release -p rusty_multimodal_db --example paged_gate_memory_open 2>&1 | tee -a gates-run.txt
{ git rev-parse --short HEAD; df -T "$PAGED_BENCH_DIR" | tail -1; free -g | head -2; date -u; } | tee -a gates-run.txt
```

The last line records the commit, filesystem, RAM and date. For G2, pick
`<n>` from the RAM `free -g` shows: records x 1 KiB must exceed it (for
64 GiB, about 70,000,000).

## Reference baseline (map layout)

Not recorded yet; see Status.

## Smoke run (not the gate reference)

Windows 11 workstation, x86_64, 24 logical CPUs, NTFS, commit `633ff41f4`
(main), 2026-11-29. Median of 3 runs. Page cache not dropped (Windows), so G2
rounds are warm.

G1, 10,000 records, µs per operation:

| level | store | insert | replace | get | delete | reopen ms | again ms |
|---|---|---|---|---|---|---|---|
| group | map | 61.63 | 53.47 | 0.43 | 54.09 | 168.19 | 6.35 |
| group | sqlite | 112.47 | 251.14 | 2.68 | 288.49 | 1.23 | 0.71 |
| no-sync | map | 16.05 | 2.38 | 0.13 | 2.12 | 184.40 | 6.49 |
| no-sync | sqlite | 21.22 | 17.37 | 2.64 | 22.35 | 1.37 | 0.75 |

G2, 15,000 records with 1 KiB bodies, 5,000 gets per round (warm): map
0.36 µs/get, SQLite 5.66 µs/get.

G3, 15,000 records: `rusty_tick`-shaped stack 20.13 ms; `Memory` stack with
full-text 109.44 ms.

G4, 15,000 records with 1 KiB bodies: 27.5 MiB RSS after open over a 5.6 MiB
base, about 1,531 B per record (working set on Windows, not Linux RSS).
