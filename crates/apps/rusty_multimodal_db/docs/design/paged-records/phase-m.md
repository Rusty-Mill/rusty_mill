# Paged records: phase M measurements

What `STORAGE-PAGED-RECORDS-DESIGN.md` §10 asks phase M to settle: the phase 4
rollout order, the PAGED-G4 RAM target per consumer, when phase 6 (persisted
full-text) starts, and whether remind-me migrates. Card #1110 (this file);
the decisions themselves are card #1112.

## Read this first: these are model rows, not measurements of real stores

No consumer's real store was available, and `examples/footprint.rs` opens only
its own record types (synthetic first: D1107, mem_5ebd1ff0999448cb99965436008b1f38).
So the table below measures the **engine** on synthetic
stores at four body sizes. Each consumer is then placed on that curve by its
record type. A consumer's row is only as good as the body-size guess beside it.
Real backups of the top one or two consumers replace the guesses (see
"What would change this").

## Method

- Tool: `crates/apps/rusty_multimodal_db/examples/footprint.rs` (PR #2324),
  `gen` then `measure`, each in a fresh process, release build, on a private
  copy of the generated store.
- Bodies are a repeated sentence, so **full-text and compression-like effects
  are understated** (the same few tokens recur in every record).
- Timing columns are narrower than the RSS columns. `reopen` and `compact`
  time the core only for `tick` (the `Ordered` layers are not rebuilt) and
  leave out the full-text rebuild for `memory`. The 1,000 appended writes always
  carry a 1 KiB body, whatever body size the store was generated with, so the
  64 KiB rows time a mixed-size store, not 1,000 more 64 KiB records. They are
  not consumer-stack reopen times or same-shape write and compaction costs.
- One run per row. Reopen and compact times vary a lot between single runs
  (the 1 KiB `core` reopen of 405 ms against 137 ms for `tick` has the same
  work), so read them as an order of magnitude only.
- Machine: sandbox, Linux 6.18 x86_64, 4 logical CPUs, 16 GiB, ext4. **Not
  serv**, the reference machine (`gates.md`); G4 targets need a rerun there.
- Commit: `main` at 9cadf2bf plus PR #2324's example.
- Kinds: `core` is one `GenericMmapStore`; `tick` is the core under two
  `Ordered` layers; `memory` is the server `Memory` stack plus a full-text
  index over content and tags.

## Engine curve (map layout, today)

MiB unless stated. "Body MiB" is records times body bytes. "Body share" is body
MiB over the RSS growth from baseline to the last step; "index share" is the
growth added after the core opened (layers and full-text) over the same
growth. Times are ms.

| kind | body B | records | body MiB | disk | RSS base | RSS core | RSS layers | RSS full-text | RSS last | body share | index share | reopen after 1000 writes | compact |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| core | 256 | 15000 | 3.7 | 5.3 | 2.5 | 16.1 | - | - | 16.1 | 27% | 0% | 63.3 | 59.4 |
| tick | 256 | 15000 | 3.7 | 5.3 | 2.6 | 16.2 | 16.2 | - | 16.2 | 27% | 0% | 65.9 | 34.9 |
| memory | 256 | 15000 | 3.7 | 6.6 | 2.6 | 25.5 | 29.5 | 30.2 | 30.2 | 13% | 17% | 133.4 | 71.3 |
| core | 1024 | 15000 | 14.6 | 16.3 | 2.6 | 38.1 | - | - | 38.1 | 41% | 0% | 404.8 | 138.1 |
| tick | 1024 | 15000 | 14.6 | 16.3 | 2.6 | 38.2 | 38.2 | - | 38.2 | 41% | 0% | 137.0 | 90.0 |
| memory | 1024 | 15000 | 14.6 | 17.6 | 2.6 | 47.5 | 51.5 | 53.4 | 53.4 | 29% | 12% | 301.6 | 147.1 |
| core | 8192 | 15000 | 117.2 | 118.8 | 2.6 | 242.2 | - | - | 242.2 | 49% | 0% | 1037.7 | 504.3 |
| tick | 8192 | 15000 | 117.2 | 118.8 | 2.6 | 242.2 | 242.2 | - | 242.2 | 49% | 0% | 779.8 | 426.3 |
| memory | 8192 | 15000 | 117.2 | 120.1 | 2.6 | 251.5 | 256.6 | 274.8 | 274.8 | 43% | 9% | 960.3 | 597.6 |
| core | 65536 | 2000 | 125.0 | 125.2 | 2.5 | 253.2 | - | - | 253.2 | 50% | 0% | 944.7 | 480.4 |
| tick | 65536 | 2000 | 125.0 | 125.2 | 2.5 | 253.3 | 253.3 | - | 253.3 | 50% | 0% | 851.6 | 438.7 |
| memory | 65536 | 2000 | 125.0 | 125.4 | 2.6 | 254.6 | 255.2 | 277.5 | 277.5 | 45% | 8% | 908.8 | 456.9 |

What it shows:

- RSS grows by about 2x the body bytes once bodies are 8 KiB or more (49-50%
  body share at 8 KiB and 64 KiB). The cause (image plus decoded map) is not
  investigated here.
- At small bodies (256 B) fixed per-record cost dominates: 27% body share on
  `core`, and the `memory` stack's edges and sorted index add 17%.
- The `Ordered` layers cost nothing visible at this precision (`tick` equals
  `core`): sorted `i64` keys are tiny next to bodies.
- The RSS step from "layers" to "full-text" (1.9 MiB at 1 KiB, 18 MiB at 8
  KiB) is incremental process RSS, **not the size of the index**. The core was
  dropped and reopened before indexing, so the allocator could reuse memory
  already resident, and the index keeps an 8-byte occurrence per token (repeated
  tokens included), so 15,000 documents need more than 1.9 MiB for occurrences
  alone. These rows say nothing reliable about full-text size.
- The design's draft-1 figure (110 MiB at 15,000 memories, about 800 B each)
  does not match this sandbox row (53 MiB at 1 KiB). Real memories carry tags,
  metadata and edges. Not reconciled; the hub is retired (#1111), so it is no
  longer a migration question.

## Consumers placed on the curve

Facts are from each consumer's source on `main` at 9cadf2bf. **Body size and
record count are guesses** until a real backup is measured, and are marked so.

| consumer | record type and stack | body-bearing fields | assumed body | where it sits |
|---|---|---|---|---|
| rusty_mux session store (C45) | `SessionRecord` (windows and blocks inline), core with one `bool` index | none large: names, sizes, layout text | under 1 KiB, a handful of records (guess) | below the curve; RSS is a few MiB |
| rusty_tick | `Task` (title, notes, checklist items, tags), core plus two `Ordered`, plus `FullTextIndex` and a tag map in the store | `notes`, `items` | 256 B to 1 KiB (guess) | 256 B to 1 KiB rows of `tick`, plus the full-text delta from `memory` |
| fair_play | `Card` (name, conception, planning, execution, standard-of-care list), person and card production stacks | the four text fields | about 1 KiB (guess) | 1 KiB rows |
| rusty_multimodal_db server tables | `Memory`, `Entity`, relation stacks | `Memory.content`, `metadata_json` | about 800 B (design figure) | 1 KiB rows of `memory` |
| orch-store | `Store` (`lib.rs:228`) holds 13 tables plus 3 optional ones, each a `SegmentStore` opened with `open_segments`: **already on the segment layout at 9cadf2bf**. Body-bearing: `GoalRecord` (`tasks`, `entries`), `AssignmentRecord` (`assignments`, `links`) | goal tasks and board entries, assignment rows | 1 KiB to 8 KiB (guess) | not a map-layout consumer any more; a 1 to 8 KiB row here is a hypothetical map-layout estimate only |
| rleval-app (`mmdb` feature) | `Blob { id, saved_at, payload: Vec<u8> }`, core only, the payload is the session as JSON | the whole payload | 8 KiB and up (guess) | 8 KiB to 64 KiB rows: body-dominated |

## What the numbers suggest (a recommendation for the owner, not a decision)

1. **Rollout order, biggest body share first:** rleval-app, then rusty_tick,
   then fair_play and the server tables, then the mux session store last (too
   small to matter; it moves with the default flip). orch-store is already on
   segments at 9cadf2bf; its real segment-layout RSS is the first real data
   point and this tool does not measure it.
2. **G4 target:** keep the design's reference target (RSS at least 4x below the
   map layout at 1,000,000 records of 1 KiB with two indexes) for the
   body-heavy consumers only: rleval-app and rusty_tick (check orch-store
   against it after the fact). Set no
   per-consumer target for the rest; their RSS is a few tens of MiB at any
   plausible size. Final numbers need the serv rerun.
3. **Phase 6 (persisted full-text):** these rows give no basis for the timing.
   The only code outside the engine that uses a full-text index is rusty_tick
   (`store.rs`), so phase 6 matters to one consumer. Deciding when needs the
   index's own size on real text (a count of its occurrences, not process RSS),
   which this tool does not report yet.
4. **remind-me:** no, do not migrate it in phase 4. The hub is retired and
   remind-me's store is moving to SQLite (R4); #1111 is superseded.

## What would change this

- A real rleval-app or rusty_tick backup (quiescent, copied by the owner) with
  its real body sizes: moves rows 1 and 2 and the G4 scope.
- Reporting the full-text index's own size: needed before phase 6 timing.
- A rerun on serv: sets the G4 numbers.
- agent-cloud ac-store (other repo): not measured; no backup is reachable.

## Decisions

Card #1112 is answered by D1129 (mem_06c28d5e667a4858aedb04c8f5777bd4), Nano, 2026-12-14. Where that decision and the recommendation above differ, D1129 governs.

## Status correction, 2026-12-14

The consumer inventory and the recommendation above were written without
knowing which programs are still live. Per the owner on 2026-12-14: rusty_tick
is retired (also remind-me mem_a6977fc75ec24fa2a3b1a063eaccfa0b), the RL eval
app is frozen, fair play is deployed, and the multimodal server app is retired.
orch-store is already on segments. The "Consumers placed on the curve" rows for
rusty_tick, rleval-app and the server tables are therefore not rollout
candidates, and the rollout order, G4 scope and phase 6 notes in "What the
numbers suggest" are superseded by D1129. The engine curve above is unchanged.
