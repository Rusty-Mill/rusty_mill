# Spike 5: idle-terminal memory, with and without parking

Card #286, risk R8, feeds C22/C28 (#287). Measurement only: the harness is
[evidence/spike5-harness.rs.txt](evidence/spike5-harness.rs.txt) (a throwaway
`rusty_term_core` example; nothing merged but this report). IDs D500-D519 are
reserved for this thread's pack rows.

## Method

- Each block is a `rusty_term_core` `Grid` 200x50 plus its `AnsiParser`, the
  state `rusty_mux_server` keeps per block (PTY, outbox and process handles
  are not counted; they are the same parked or not).
- **full**: 10,050 lines of coloured build-log output, so the 10k scrollback
  (`SCROLLBACK_MAX`) is full. **prompt**: 20 lines and a prompt, an idle shell.
  **zero-scrollback** (the last row): `spill_evicted(true)` and
  `set_scrollback_max(0)`, so history goes straight to the spool. This is
  **not** what the server does today: `BlockRt::keep_history` spools only the
  lines evicted past the default 10,000-line cap and leaves the cap alone, so
  a production block with a full scrollback is the 16 MB row. The row shows
  what a block would cost if its in-memory scrollback were capped at 0
  (C23's `--scrollback 0` does that for new blocks).
- Parking prototype: `checkpoint::encode` (RTCP v6), drop the grid,
  `malloc_trim(0)` (without it glibc keeps the freed pages and RSS does not
  fall, so the first run overstated parked cost). Wake: `checkpoint::decode`.
- RSS from `/proc/self/statm`, delta over the empty process, per block.
  Release build, Linux, 4 vCPU cloud container, 1 run per cell (the numbers
  were stable across n within a few percent).

## Numbers (per block)

| Case | n | Live RSS | Snapshot | Parked RSS | Encode | Wake avg / worst |
|---|---|---|---|---|---|---|
| full, no spill | 10 | 16.2 MB | 895 KB | 962 KB | 5.3 ms | 8.6 / 12.4 ms |
| full, no spill | 100 | 16.2 MB | 904 KB | 913 KB | 5.8 ms | 6.0 / 12.3 ms |
| full, no spill | 300 | 16.2 MB | 911 KB | 914 KB | 5.7 ms | 6.7 / 16.5 ms |
| prompt, no spill | 100 | 115 KB | 3 KB | 10 KB | 37 us | 40 / 123 us |
| prompt, no spill | 1000 | 113 KB | 3 KB | 6 KB | 35 us | 30 / 140 us |
| full, zero scrollback (not today's server) | 1000 | 115 KB | 6 KB | 7 KB | 31 us | 32 / 133 us |

1000 full no-spill blocks need 16 GB live; the run was killed by the OOM
killer at 16 GB, which is itself the finding for C23.

## Findings

1. A block with a full 10k scrollback costs 16 MB live and 0.9 MB parked
   (18x). Rex's ~5 MB and ~400 KB claims (R8) are the right order for a
   typical block; our worst case is three times their 5 MB.
2. C70 does not shrink a block's memory today: the server keeps the full
   10k-line scrollback in memory and spools only what is evicted past it. An
   idle shell costs ~115 KB live and ~3-6 KB parked (about 19x), so 1000 idle
   shells fall from ~115 MB to ~6 MB: real, small. A block that has filled
   its scrollback is the 16 MB case, and parking it saves 15 MB. With the
   scrollback capped at 0 this build-log workload costs ~115 KB however much it
   printed. That is not a general cap: the grid's hyperlink (OSC 8) and
   grapheme-cluster tables only grow, are not freed as lines leave, and are
   part of the checkpoint, so output with many distinct links can retain
   megabytes (not measured here; C23 `--scrollback` is the other lever).
3. The history of a spilled block stays on disk in its spool (up to 64 MB,
   D75), not in the snapshot. Parked disk cost is spool + snapshot, so C28
   must cover the spool too, or state that the spool is out of scope.
4. Wake costs under 150 us for an idle block and ~6-16 ms for a full
   10k-scrollback block without spill. Both are under a frame at 60 Hz for
   the idle case and under two for the full one.
5. Not measured: a real server with real PTYs, kitty images (RTCP carries
   them only through `encode_with_images`), multi-GB working sets.

## Recommendation for C22 (#287)

Build it: encode the grid and parser, drop them, rebuild on first input,
output, attach or resize. An idle time of about 10 minutes keeps wake
latency off every interactive path; the server ships with parking off until
`--park-after` is given. The saving is large for blocks that have
filled their scrollback (16 MB to 0.9 MB, wake 6-16 ms) and small for idle
shells (~110 KB), so park by idle time, not by count. The C23 block limit and
C22 matter together: 1000 unparked full blocks do not fit in 16 GB. C28 encrypts the snapshot (and
decides about the spool). Encryption needs a crypto choice that is an owner
gate; the key-management note comes first (#287).
