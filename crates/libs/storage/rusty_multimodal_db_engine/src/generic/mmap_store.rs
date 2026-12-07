//! The generic, durable storage core — the generic equivalent of
//! `src/durability/mmap_store.rs`'s `MmapAgeStore`, and the piece that
//! makes [`super::production::GenericProductionStore`] real durability
//! rather than a purely in-memory composed stack wrapped in a `RwLock`.
//!
//! # Hand-fused, like `MmapAgeStore`, not built from `BaseStore`/`Indexed`/`Scanned`
//!
//! `MmapAgeStore` doesn't wrap `CanonicalCachedStore` — it rebuilds the
//! same canonical-map/breed-index/position-index architecture directly,
//! with the mutable field backed by `MmapMut` instead of a plain `Vec`
//! (see `src/production.rs`'s own module docs for the full account of why:
//! `CanonicalCachedStore`'s private fields aren't reusable across
//! durability variants without either duplicating them or breaking
//! encapsulation). [`GenericMmapStore`] follows the identical precedent,
//! generically: it does not wrap [`super::store::BaseStore`]/
//! [`super::store::Indexed`]/[`super::store::Scanned`] — it rebuilds their
//! combined shape (one `IndexedField` + one `ScannableField`) directly,
//! with the scannable field's cache backed by `MmapMut`. Composable
//! capability layers (`Symmetric`, `Reversed`) can still be stacked *on
//! top* of a `GenericMmapStore` exactly as they stack on `BaseStore` —
//! their forwarding impls are generic over the inner store type, so they
//! don't care whether what's underneath is in-memory or mmap-backed. This
//! is what lets [`super::order_customer::OrderProductionStack`] reuse
//! `Reversed` completely unchanged.
//!
//! # Scoped to exactly one `IndexedField` and one `ScannableField`, by design
//!
//! `MmapAgeStore` only ever durably tracks one mutable field (`age`) —
//! `docs/decisions/ADR-0009-generic-schema-design-proposal.md` §4.2 is
//! explicit that generalizing mmap durability to more than one mutable
//! field is a real redesign (a string-heap/fixed-layout problem), not an
//! incremental extension, and out of scope for this round. `GenericMmapStore`
//! keeps that same one-durable-field scope, generically: it is parameterized
//! over exactly one `IndexedField` marker (mirroring `breed_index`,
//! immutable after construction) and exactly one `ScannableField` marker
//! (mirroring `age`, the one mutable, mmap-backed field). A domain that
//! wants a *second* mutable durable field doesn't widen this type — it
//! stacks an [`MmapScanned`](super::mmap_scanned::MmapScanned) layer on
//! top, one slot file per field (`STORAGE-017`; see the last section
//! below). This store stays exactly as scoped as it was.
//!
//! # A finding from wiring this up: write-through consistency needed a new trait method
//!
//! Building this surfaced something the in-memory spikes never exercised:
//! [`GetById::get`] has to return a record whose scannable field reflects
//! the *latest* `UpdateField::update` write, the same write-through
//! consistency every hand-written backend in this crate already has
//! (`CanonicalCachedStore::update_age` mutates both its canonical record
//! and its cache). The original design's `ScannableField` trait had no way
//! to write a new value back into a record it didn't already own the
//! layout of — `set_scannable_value` (`traits.rs`) was added specifically
//! to close this gap for the durable path. It is **not** yet threaded
//! through the in-memory `Scanned`/`BaseStore` composition (`store.rs`) —
//! see `traits.rs`'s doc comment on `set_scannable_value` for why that's a
//! separate, larger piece of work (the same O(N²) marker-pair problem
//! `forward_scannable_pairs!` already solves for `ScanField`/`UpdateField`
//! would need solving again for a record-mutating capability), not
//! attempted in this round.
//!
//! # Persisted slots are keyed by record identity, not array position
//!
//! **Fixed in a follow-up round** — the schema-evolution diagnosis that
//! motivated it found the real fragility in the original design: each
//! persisted slot held only the scannable value's raw bytes, addressed by
//! `position * BYTE_WIDTH`, where `position` was whatever index the
//! record happened to occupy in the caller-supplied `records: Vec<R>` *at
//! that specific `create`/`open` call* — nothing in the file itself
//! recorded which record a value belonged to. If the caller ever
//! supplied `records` in a different order between `create` and a later
//! `open` (a real possibility this crate's own convention invites,
//! externally-supplied `records` being rebuilt fresh every call — see
//! `crate::durability`'s own module docs), position N's persisted value
//! silently got attributed to whatever record now sat at position N: no
//! error, no panic, just wrong data under a real id.
//!
//! Each slot now holds `(id, value)`, both fixed-width
//! ([`MmapFieldValue`] extended to cover [`uuid::Uuid`] for exactly this
//! purpose): `[R::Id::BYTE_WIDTH bytes][R::ScanValue::BYTE_WIDTH bytes]`,
//! contiguous. [`GenericMmapStore::open`] reads every persisted `(id,
//! value)` pair up front and reconciles it against the caller-supplied
//! `records` **by id**, not position — reordering `records` between calls
//! now has no effect on which value a given id reads, which is exactly
//! the bug this closes. A `HashMap<Uuid, Value>`-shaped index built from
//! the file, same shape as every canonical-store index this project has
//! built from the start, not a novel idea — just finally applied to this
//! one path.
//!
//! ## Explicit behavior for the two mismatch cases
//!
//! The invariant that must hold, unconditionally: **a persisted value is
//! never attributed to an id other than the one it was written under.**
//! Given that, two mismatches between "what's in the file" and "what
//! `records` currently says exists" are possible, and each is handled
//! deliberately, not by accident:
//!
//! - **A persisted id has no matching record in the caller's current
//!   `records`** (stale — removed since the last write that included
//!   it). Its slot is simply never referenced: not added to
//!   [`GetById`]/[`FilterEq`]/[`ScanField`]'s visible state, which are
//!   all built from `records` the same way they always were. The bytes
//!   physically remain in the file (this round doesn't add compaction —
//!   a real, stated cost, not a silent one: the file can only grow, never
//!   shrink, across repeated `open` calls that omit previously-known
//!   ids), but are otherwise inert.
//! - **A record in the caller's current `records` has no persisted
//!   entry** (new — added since the last write). It's treated exactly
//!   the way [`GenericMmapStore::create`] treats every record: seeded
//!   from that record's own [`ScannableField::scannable_value`], and a
//!   new slot is appended to the file for it (growing the file, unmapping
//!   and remapping as needed) so it's durable from this point forward.
//!
//! Both are exercised directly in this module's tests, alongside a
//! reopen-with-reordered-records regression test confirming the original
//! silent-misattribution bug is gone.
//!
//! ## `scan` had to change too, for the same reason
//!
//! [`ScanField::scan`]'s old bulk `chunks_exact` read walked every byte
//! in the file — safe under the old design, where the file's size and
//! `records.len()` were always identical by construction. Once a stale
//! record's slot can outlive it (see above), that's no longer true: a
//! blind full-file scan would leak a removed record's value into
//! [`ScanField::scan`]'s result. `scan` now iterates only the positions
//! `GenericMmapStore::position_index` currently maps to a live id,
//! keeping the original bulk `chunks_exact` fast path when every slot in
//! the file is still live (the common case — no record has ever been
//! dropped between an `open` and the `records` now supplied), falling
//! back to per-position reads, sorted for locality, only when it isn't. A
//! real, measured cost of the fix in the general case; see this round's
//! own report for the numbers.
//!
//! # A versioned header, so a stale file is at least detectable
//!
//! **Fixed in a follow-up round.** The schema-evolution diagnosis's
//! headline finding was that nothing in *either* durability path's
//! persisted format carries a version marker — nothing would tell a
//! reader a file predates the code opening it. For `GenericMmapStore`
//! specifically, confirmed directly (not assumed) before designing
//! anything: the on-disk format described above genuinely has no header
//! of any kind — [`GenericMmapStore::create`] writes `records.len() *
//! slot_width()` bytes starting at file offset 0, and
//! [`GenericMmapStore::open`] reads them back from offset 0 the same way,
//! with nothing at any fixed offset a reader could check.
//!
//! Every file `GenericMmapStore::create` writes now begins with a fixed
//! `HEADER_LEN`-byte header — an 8-byte `MAGIC` constant, then
//! `SCHEMA_VERSION` as a little-endian `u32` (via the same
//! [`MmapFieldValue`] round-trip every id/value already uses) — followed
//! by the id+value slot layout, otherwise unchanged. [`GenericMmapStore::open`]
//! reads and checks this header *before* touching any slot data:
//!
//! - Magic bytes don't match (or the file is too short to even hold a
//!   header) → [`DurabilityError::InvalidMagic`] — not a
//!   `GenericMmapStore` file at all, full stop.
//! - Magic matches but the version doesn't →
//!   [`DurabilityError::SchemaVersionMismatch`], naming both the found
//!   and expected version. Nothing past the header is read in this case —
//!   no attempt to reconcile records against a slot layout this build
//!   doesn't actually know how to interpret.
//! - Both match → proceeds exactly as before this round.
//!
//! **Detection only, deliberately.** No migration path is built for a
//! version mismatch — the point of this round is giving a real migration
//! story something reliable to check *for*, not building that story
//! speculatively with no real old-to-new migration to test against yet.
//!
//! **One inherent, one-time limitation, stated plainly rather than
//! glossed over**: a file written by the *previous* round (id+value
//! slots, no header — the fix immediately before this one) has no magic
//! number at all, so reopening one now correctly fails, but as
//! `InvalidMagic`, not `SchemaVersionMismatch` — there is no way to
//! retroactively distinguish "an older version of this exact store" from
//! "an unrelated file" for a format that never had a version concept to
//! begin with. Every file written *from this round forward* gets the real
//! distinction; this one prior format simply predates the marker that
//! would have let it be told apart.
//!
//! # A trailing commit marker, so a crash can't produce a torn slot
//!
//! **Fixed in a follow-up round.** The crash-safety diagnosis
//! (subprocess `SIGKILL`, not a graceful drop — see that round's own
//! harness, `src/bin/crash_safety_harness.rs`) reproduced a real torn
//! write 8/8 times: a crash between a new slot's id write and its value
//! write leaves a slot with a *valid-looking id paired with a stale or
//! garbage value* — data that passes the schema-version/magic-number
//! check while being silently wrong. That diagnosis specifically
//! exercised slot **creation** (`create`, and `open`'s new-slot append
//! path, both of which write a slot's id then its value as two
//! independent, unsynchronized writes); this round's own diagnosis pass
//! (see `open`'s doc comment on `is_committed`) checked the **update**
//! path too, directly, rather than assuming the same fix automatically
//! covers it.
//!
//! Every slot now carries one extra trailing byte — `COMMITTED` — after
//! its id and value, written strictly *last*, once both of those are
//! fully in place: `SlotFile::write_slot_into` is the single function that
//! performs a slot's id write, then its value write, then its marker
//! write, in that exact order, and both call sites that ever established a
//! slot's identity at the time (`create`'s per-record loop, and a
//! `write_slot` wrapper `open`'s new-slot path used) went through it —
//! one function, not two independently-maintained copies of the same
//! three-step order, so they couldn't drift apart the way the original
//! id/value split implicitly invited. (`write_slot` was later replaced by
//! `SlotFile::append_committed_slot` — see this module's own "next free
//! slot" race section — which builds the identical three-field layout
//! but commits it through a different mechanism; `write_slot_into` itself
//! is unchanged and still the one place that byte layout is defined.)
//! `SlotFile::is_committed` reads that byte back; [`GenericMmapStore::open`]'s
//! reconciliation pass skips any slot whose marker isn't set, exactly as
//! if that id had never been persisted at all — the record it belongs to
//! (if still current) falls into the ordinary "no persisted entry yet"
//! path and gets a fresh, properly-committed slot appended, while the
//! torn slot's bytes stay in the file, inert, the same documented,
//! already-accepted cost every other stale/orphaned slot has (no
//! compaction).
//!
//! **Why a single trailing byte, not "id written last" instead**: the id
//! field is 16 bytes ([`uuid::Uuid`]); relying on *that* write itself
//! being atomic would trade one unverified assumption for another — this
//! project has no guarantee a 16-byte `copy_from_slice` is atomic with
//! respect to a process-level crash across every platform/filesystem this
//! crate might run on. A single byte is the smallest unit this code can
//! write at all, which is about as close to a real atomicity guarantee as
//! this gets without much heavier machinery (a write-ahead log, or
//! copy-on-write) — stated explicitly, per this project's own convention
//! of naming its durability assumptions rather than leaving them
//! implicit, not proven beyond what "smallest possible write" implies.
//! `SlotFile::is_committed`'s own doc comment covers the update path's
//! separate, narrower assumption in the same spirit.
//!
//! **Another one-time limitation, same shape as the header round's own**:
//! a file written by the *previous* round (id+value slots, header, no
//! commit marker) has a different `SCHEMA_VERSION` recorded in its
//! header, so reopening one now correctly fails as
//! [`DurabilityError::SchemaVersionMismatch`] rather than being misread
//! under the new, wider slot layout — the version bump this round makes
//! is exactly what the header round built the mechanism to catch.
//!
//! **Detection-and-repair, not detection-only this time**: unlike the
//! header round (which only detects a version mismatch, deliberately not
//! migrating), a torn slot found mid-reconciliation is actively repaired
//! in place, by the same "append a fresh slot for a record with no
//! persisted entry" path `open` already had — no separate migration
//! machinery needed, since a torn slot and a genuinely-new record are, by
//! construction, indistinguishable to `open`'s reconciliation pass once
//! the marker excludes the torn one.
//!
//! # The "next free slot" race — a second process's append can land on the exact same slot
//!
//! **Fixed in a follow-up round.** The multi-process diagnosis round (a
//! real two-*live*-process harness, `src/bin/multiprocess_harness.rs` —
//! contrast the crash-safety harness above, which kills one process
//! mid-work; this one lets both run to completion and race) reproduced
//! this directly, 24/24 trials: [`GenericMmapStore::open`]'s previous design decided
//! a new record's slot position purely from `existing_slot_count`, a
//! value read from *this process's own* memory-mapped view of the file's
//! length, before growing it. Two processes opening concurrently, each
//! with at least one record neither has a persisted slot for yet, both
//! read the same pre-growth length, both compute the identical
//! `existing_slot_count`, and both then write their own new record's
//! `(id, value, marker)` bytes starting at that same byte offset —
//! genuinely interleaved writes into the same slot, not just a logical
//! disagreement. Confirmed both by direct raw-byte inspection of the
//! collided slot (whichever process's write physically landed last wins;
//! the other's id is nowhere in the file, overwritten mid-air) and, more
//! directly, by a losing process's own very next read of its own
//! just-written record observing the *other* process's value.
//!
//! **The fix moves the position decision out of this process's own,
//! necessarily-stale read and into the kernel**, via `O_APPEND`.
//! `SlotFile::append_committed_slot` opens a dedicated file handle with
//! the `append` flag set and performs exactly one `write_all` call per
//! missing record, each carrying that slot's fully-formed bytes — id,
//! then value, then the trailing `COMMITTED` marker, precomputed into
//! one buffer, so the write that lands the slot's identity *is* the
//! write that commits it, one syscall, not three separate mmap writes
//! racing anything. POSIX specifies that for a regular file opened with
//! `O_APPEND`, the repositioning to end-of-file and the write itself are
//! atomic with respect to other `O_APPEND` writers using *separate* open
//! file descriptions of the same file — which is exactly this shape:
//! two processes, two independently-`open()`ed handles, each blindly
//! `write_all`ing its own slot's bytes. Each write is placed by the
//! kernel past whatever any concurrent appender (this process's own
//! prior append, or another process's) has already written; two
//! processes can no longer choose the same byte offset because neither
//! of them is choosing it at all anymore.
//!
//! A new record's actual position is then read back from *that specific
//! write's own* resulting file offset (`stream_position`, an `lseek(..,
//! SEEK_CUR)` against the same handle that just wrote it) — not
//! recomputed from file length, which would just reintroduce the same
//! race one level up. This is safe to query without any coordination:
//! a file offset lives on the open file description the `append()` call
//! created, private to whichever process (and even which handle within
//! that process) owns it; no other process's append can perturb it.
//!
//! **Verified directly against the real two-process harness, not just
//! cited from the POSIX text** — this round's own report has the exact
//! trial count; the previously-100%-reproducible collision (raw slot
//! bytes belonging to only one of the two racing ids, the other
//! silently gone) no longer occurs at all, across repeated trials, and a
//! third-party reopen after the race sees both records, each at its own,
//! distinct position.
//!
//! **One accepted, explicit platform caveat, the same shape this
//! module's other durability assumptions get**: the atomicity POSIX
//! documents for `O_APPEND` is a *local filesystem* property (ext4,
//! xfs, btrfs, and similar all honor it) — NFS is a well-known,
//! explicitly-documented exception, where two NFS clients' `O_APPEND`
//! writes can still race each other. This crate has no NFS-backed
//! deployment target today; the caveat is named, not silently assumed
//! away, and not engineered around, matching this module's own stated
//! convention of naming its durability assumptions rather than leaving
//! them implicit.
//!
//! **Why `O_APPEND` over a cross-process file lock**: a lock (`fs2`,
//! `fd-lock`, or similar) wrapping the whole claim-and-write step would
//! also close this race, unconditionally, on every platform including
//! NFS, at the cost of a new dependency and serializing every
//! concurrent append against every other one for the lock's whole
//! critical section. `O_APPEND` closes the *identical* race using a
//! mechanism the kernel already provides for exactly this shape of
//! problem, no new dependency, and no serialization broader than what
//! each individual `write_all` call already implies — genuinely
//! concurrent appends from different processes can proceed without
//! blocking each other at all, they just can't land on the same bytes.
//! Given it demonstrably holds up under real, repeated cross-process
//! testing on this crate's actual target platforms, it's the simpler
//! mechanism for a real, verified guarantee here — not a case where this
//! project's general preference for the simple, universally-correct
//! default (documented in `src/production.rs`'s own `RwLock`-over-
//! sharding rationale) points the other way; that preference exists for
//! when the "clever" option's correctness is uncertain or costly to
//! verify, not as a rule to prefer more machinery once the simpler one
//! is confirmed to actually work.
//!
//! **No `SCHEMA_VERSION` bump** — the bytes a fixed slot ends up holding
//! are identical in shape and content to what the previous design wrote
//! (id, then value, then `COMMITTED`, at some slot position); only the
//! *mechanism* by which a new slot's position is chosen and its bytes
//! land changed, not the on-disk format itself. A file written by either
//! design opens identically under the other.
//!
//! **Deliberately unchanged**: `create`'s own initial-write race (two
//! processes calling `create` on the same path at once) is a separate,
//! already-diagnosed question — found to resolve cleanly in 24/24 trials
//! but accidentally, not by any actual guarantee (`create`'s
//! `.truncate(true)` still races another process's live mapping with
//! nothing in the code making it safe by construction). This round's fix
//! is scoped to the append/slot-claiming path `open` uses for records it
//! discovers have no persisted slot yet — the specific mechanism this
//! module's own diagnosis round named as a real, reproducible hazard.
//! `create`'s race is untouched here.
//!
//! # A companion record blob, so the files are portable on their own
//!
//! **Fixed in a follow-up round** (`STORAGE-015`, ADR-0017,
//! `docs/design/GENERIC-STORE-PORTABILITY-DESIGN.md`). Everything above
//! persists exactly one field per record — the mmap-backed
//! [`ScannableField`] — so a `.mmap` file alone could never rebuild the
//! records: [`GenericMmapStore::open`] has always needed the caller to
//! hand the full `Vec<R>` back in, which is the same one-durable-field gap
//! `ProductionStore` closed in `STORAGE-014`, and this round closes it the
//! same way. [`GenericMmapStore::create`] now also writes the complete
//! record set, `bincode`-serialized behind a fingerprinted header, to a
//! companion file at `<path>.records` (see `generic::record_blob`, which
//! shares its header layout, hash, and atomic write with the `Dog` blob);
//! [`GenericMmapStore::open`] checks that companion's 28-byte tagged
//! header against a fingerprint of the records it was given and rewrites
//! the blob only when they differ — so a directory written before this
//! round (mmap file only) heals on its first `open`, and the steady-state
//! reopen with the same dataset costs one fingerprint pass and one small
//! read, never a file write. Two new constructors read the companion
//! back: [`GenericMmapStore::read_portable_records`] (the persisted
//! `Vec<R>`, in its original order — relationship layers built above the
//! store need that order to be deterministic) and
//! [`GenericMmapStore::open_portable`] (`open` fed from it, so the pair
//! of files is a complete, copyable store). The `.mmap` file's format,
//! header, slot layout, and reconciliation are untouched; the visible
//! changes to the type are the `Serialize + DeserializeOwned` bound on
//! `R`, which a record must satisfy for the blob to exist at all, and —
//! on the four file constructors only — the [`SchemaTag`] bound, which
//! names the record type in the blob's header so a companion written for
//! one `R` is refused by name when opened as another instead of being
//! decoded as whatever it happens to deserialize to (`STORAGE-015`
//! v0.2.0, `SCHTAG-FR-001`/`-002`; see `generic::record_blob`'s "The
//! schema tag" section).
//!
//! # One slot-file engine, shared with the per-field layer
//!
//! **Refactored in a follow-up round** (`STORAGE-017`, ADR-0020,
//! `docs/design/MULTI-FIELD-MMAP-DURABILITY-DESIGN.md`). Everything this
//! module's sections describe about the `.mmap` file itself — the
//! `MAGIC`/`SCHEMA_VERSION` header, the id+value+`COMMITTED` slot layout,
//! the `O_APPEND` single-`write_all` append, the re-map after appending —
//! moved verbatim into `generic::slot_file::SlotFile`, a crate-private
//! type that owns one mapped file and does the byte arithmetic. This
//! store keeps everything that is *policy*: the record map, the index,
//! the `position_index` reconciliation (which persisted slot belongs to
//! which live record, which records need a fresh slot), the companion
//! blob, and the permissive treatment of trailing partial bytes. The
//! file format did not change — `SCHEMA_VERSION` is still 2 and every
//! file written before the refactor opens identically — and this
//! module's tests are textually unchanged, which is how that was checked.
//!
//! The reason for the split is
//! [`MmapScanned`](super::mmap_scanned::MmapScanned): a layer that owns
//! *one* `ScannableField` in its own `SlotFile` and forwards everything
//! else to whatever it wraps, so a domain can make a second field durable
//! by stacking rather than by widening this type. That layer reconciles
//! its file the same way this store does, but refuses a file whose slot
//! body isn't a whole number of its own slots
//! ([`DurabilityError::SlotWidthMismatch`]) because it has no companion
//! blob to fall back on — a divergence this module's own permissive
//! behaviour keeps, deliberately, so nothing that opened before still
//! fails now.

use super::insert_log;
use super::insert_log::{LogEntry, LogSync};
use super::mmap_field::MmapFieldValue;
use super::query::{
    for_each_by_id, AllIds, Compact, Delete, FilterEq, ForEachRecord, GetById, Insert, Replace,
    ScanField, TryGetById, UpdateField,
};
use super::record_blob::{self, blob_path, GenericRecordBlob};
use super::segment_log::heap::SegmentHeap;
use super::slot_file::{slot_header_is_torn, SlotFile};
use super::store::{Flush, GroupCommit};
use super::traits::{IndexedField, Record, ScannableField, SchemaTag};
use super::{CompactionReport, DeleteError, InsertError, NotFound, ReplaceError};
use crate::durability::DurabilityError;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::path::Path;

// The tests below poke at the file format directly (header bytes, commit
// markers), so they need the format constants and the mapping types the
// production code no longer touches itself — `SlotFile` does.
#[cfg(all(test, feature = "research"))]
use super::slot_file::{HEADER_LEN, MAGIC, SCHEMA_VERSION};
#[cfg(all(test, feature = "research"))]
use memmap2::MmapMut;
#[cfg(all(test, feature = "research"))]
use std::fs::OpenOptions;

/// The generic, durable storage core: owns every record, one equality
/// index (`IndexMarker`), and one mmap-backed scannable field
/// (`ScanMarker`). See module docs for why it's hand-fused, not composed,
/// scoped to exactly one field of each kind, and why each persisted slot
/// carries its own record id rather than being addressed by array
/// position alone.
pub struct GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker> + ScannableField<ScanMarker>,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    /// Boxed, so the map's own entries stay small: a `HashMap` regrows in
    /// one step, moving every entry under whatever lock the caller holds,
    /// and with records inline that was every record's bytes (a 0.2–0.4 s
    /// write pause at 115 000 `rusty_remind_me` hub memories of ~800 bytes
    /// each). Boxed, a regrow moves a key and a pointer per record.
    bodies: Bodies<R>,
    index: HashMap<R::IndexValue, Vec<R::Id>>,
    /// `id` -> that id's *current* slot position in `file` — built by
    /// matching persisted ids against `records`, not by array index. See
    /// module docs for the two mismatch cases this reconciliation has to
    /// decide between.
    position_index: HashMap<R::Id, usize>,
    /// The mapped `.mmap` file itself — header, slot arithmetic, commit
    /// markers, append and re-map all live in `SlotFile`
    /// (`src/generic/slot_file.rs`) since `STORAGE-017`, shared with the
    /// per-field `MmapScanned` layer. This store keeps the policy: which
    /// slots to reuse, which records to append, and the index above.
    file: SlotFile<R::Id, R::ScanValue>,
    /// When a write's insert-log entry is synced: [`LogSync::Now`] unless
    /// a [`GroupCommit`] is open.
    log_sync: LogSync,
    /// Whether the insert log (or the segment heap) holds deferred
    /// entries not yet synced.
    unsynced: bool,
    _marker: PhantomData<(IndexMarker, ScanMarker)>,
}

/// Where a store keeps its record bodies (paged-records design §7.1,
/// ADR-0139). Which one is decided by how the store was opened, never by
/// a type parameter: `create`/`open` give `Map`, and only
/// [`super::segment_store::SegmentStore`]'s constructors give `Segments`.
enum Bodies<R: Record> {
    /// Today's layout: every record in RAM, the companion blob at
    /// `<path>.records`, and the insert log at `<path>.inserts`.
    Map {
        /// Boxed, so the map's own entries stay small: a `HashMap` regrows
        /// in one step, moving every entry under whatever lock the caller
        /// holds, and with records inline that was every record's bytes (a
        /// 0.2–0.4 s write pause at 115 000 `rusty_remind_me` hub memories
        /// of ~800 bytes each). Boxed, a regrow moves a key and a pointer
        /// per record.
        records: HashMap<R::Id, Box<R>>,
        /// The insert log at `<path>.inserts`, kept open between writes.
        log: insert_log::Appender,
    },
    /// Bodies on disk in log-structured segments, found through the
    /// heap's key directory.
    Segments(SegmentHeap<R::Id>),
}

/// The caller-derived, file-independent pieces of [`GenericMmapStore`]'s
/// state — everything built purely from the `records: Vec<R>` argument,
/// with no reference to what (if anything) is already on disk. Factored
/// into its own struct (rather than a tuple) purely for readability at
/// the `create`/`open` call sites, mirroring
/// `src/durability/mmap_store.rs`'s own `Indexes` struct. Deliberately
/// does *not* include `position_index` — unlike `records`/`index`, that
/// depends on what's actually persisted (see module docs), so
/// `create`/`open` each compute it themselves.
struct Indexes<R, IndexMarker>
where
    R: IndexedField<IndexMarker>,
{
    records: HashMap<R::Id, Box<R>>,
    index: HashMap<R::IndexValue, Vec<R::Id>>,
}

impl<R, IndexMarker, ScanMarker> GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    /// Byte offset of slot `position`'s first byte in the `.mmap` file —
    /// kept on this type, as a thin delegate, so the format tests below
    /// can corrupt a specific slot without reaching into `SlotFile`.
    #[cfg(all(test, feature = "research"))]
    fn slot_offset(position: usize) -> usize {
        SlotFile::<R::Id, R::ScanValue>::slot_offset(position)
    }

    /// True once every slot currently in the file maps to a live record in
    /// `position_index` — i.e. no record has ever been dropped between an
    /// `open` and the `records` this store was actually built from. See
    /// `SlotFile::is_gapless` for the pigeonhole argument and module docs'
    /// `scan` section for why this matters.
    fn is_gapless(&self) -> bool {
        self.file.is_gapless(self.position_index.len())
    }

    fn build_indexes(records: &[R]) -> Indexes<R, IndexMarker> {
        let mut index: HashMap<R::IndexValue, Vec<R::Id>> = HashMap::new();
        for record in records {
            index
                .entry(record.indexed_value().clone())
                .or_default()
                .push(record.id());
        }
        let records_map = records
            .iter()
            .map(|r| (r.id(), Box::new(r.clone())))
            .collect();
        Indexes {
            records: records_map,
            index,
        }
    }

    /// Make the segment data durable, then flush the slots (design §8.1),
    /// returning the first failure: the slot index is never published
    /// ahead of the bodies it points at. On the map layout, the slots only.
    ///
    /// # Errors
    ///
    /// The segment sync's error, or else the slot flush's.
    fn sync_bodies_then_slots(&self) -> Result<(), DurabilityError> {
        if let Bodies::Segments(heap) = &self.bodies {
            heap.sync()?;
        }
        self.file.flush()
    }

    /// Whether `id` has a live record.
    fn contains(&self, id: &R::Id) -> bool {
        match &self.bodies {
            Bodies::Map { records, .. } => records.contains_key(id),
            Bodies::Segments(heap) => heap.contains(id),
        }
    }

    /// The live record with `id`, without the slot overlay: in memory on
    /// the map layout, read and decoded on the segment layout.
    fn body(&self, id: &R::Id) -> Result<Option<R>, DurabilityError> {
        match &self.bodies {
            Bodies::Map { records, .. } => Ok(records.get(id).map(|record| R::clone(record))),
            Bodies::Segments(heap) => match heap.get(id)? {
                Some(payload) => Ok(Some(crate::codec::decode(&payload)?)),
                None => Ok(None),
            },
        }
    }

    /// `record` overlaid with its slot's live scannable value.
    fn overlaid(&self, mut record: R) -> Option<R> {
        let position = *self.position_index.get(&record.id())?;
        record.set_scannable_value(self.file.read_value(position));
        Some(record)
    }

    /// The live record with `id`, overlaid: what every read returns.
    fn read_overlaid(&self, id: &R::Id) -> Result<Option<R>, DurabilityError> {
        Ok(self.body(id)?.and_then(|record| self.overlaid(record)))
    }
}

/// The four file constructors, and only they, add the [`SchemaTag`] bound
/// (`SCHTAG-FR-002`): the tag is written into and checked against the
/// companion blob's header, and nothing else on the type touches the
/// blob. Every query impl, and every in-memory record type without a
/// tag, is unaffected.
impl<R, IndexMarker, ScanMarker> GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned
        + SchemaTag,
    R::Id: MmapFieldValue + Serialize + DeserializeOwned,
    R::ScanValue: MmapFieldValue,
{
    /// Build fresh: create a new `HEADER_LEN + slot_width() * records.len()`-byte
    /// file at `path` — the versioned header first, then one `(id, value)`
    /// slot per record in `records`' own order — and memory-map it.
    /// Mirrors `MmapAgeStore::create`'s overall shape, generically, with
    /// the header and id prefix this module's own docs describe. Also
    /// writes the full record set to the companion blob at
    /// `<path>.records` (see module docs, "A companion record blob") —
    /// encoded before the mmap file is touched, installed after it is
    /// complete, so a failure in either step never leaves a blob that
    /// describes a store which doesn't exist (`STORAGE-015-FR-002`).
    ///
    /// # Errors
    ///
    /// Returns [`DurabilityError::Io`] if `path`'s parent can't be
    /// created, the file can't be created/sized, the mapping fails, or
    /// the companion blob can't be written; [`DurabilityError::Serde`] if
    /// `records` can't be serialized.
    pub fn create(records: Vec<R>, path: &Path) -> Result<Self, DurabilityError> {
        let encoded_blob = GenericRecordBlob::new(&records).encode()?;
        let indexes = Self::build_indexes(&records);
        // `INS-FR-004`: a fresh store starts with no insert log — a stale
        // one left at this path by an earlier store would otherwise be
        // folded into the next `open` as if it belonged to this one.
        insert_log::clear(&insert_log::log_path(path))?;

        // Slot `i` holds record `i`, in `records`' own order — which is
        // exactly the position index, before the file even exists.
        let file = SlotFile::create(
            path,
            records
                .iter()
                .map(|record| (record.id(), record.scannable_value())),
        )?;
        let position_index = records
            .iter()
            .enumerate()
            .map(|(position, record)| (record.id(), position))
            .collect();
        encoded_blob.write(&blob_path(path))?;

        Ok(Self {
            bodies: Bodies::Map {
                records: indexes.records,
                log: insert_log::Appender::new(insert_log::log_path(path)),
            },
            index: indexes.index,
            position_index,
            file,
            log_sync: LogSync::Now,
            unsynced: false,
            _marker: PhantomData,
        })
    }

    /// Reopen `path`, reconciling its persisted `(id, value)` slots
    /// against the externally-supplied `records` **by id**, not by array
    /// position — see module docs for why, and for the explicit,
    /// deliberate behavior of the two mismatch cases this reconciliation
    /// can hit (a persisted id no longer in `records`; a record in
    /// `records` with no persisted slot yet). A record in the second case
    /// gets a freshly-appended slot, seeded from its own
    /// [`ScannableField::scannable_value`] — appended through an
    /// `O_APPEND` handle, not written at a locally-computed position; see
    /// module docs' "next free slot" race section for why.
    ///
    /// Since `INS-FR-004` (ADR-0046) the insert log at `<path>.inserts`
    /// is folded in first: every logged record whose id `records` does
    /// not hold is appended to it (log order), so a caller-supplied
    /// list need not know about runtime inserts — but a *relationship
    /// layer* built from that same caller list (`Reversed::new`,
    /// `MmapScanned::open`) would not know them either. A layered stack
    /// therefore builds from [`Self::read_portable_records`] (which
    /// includes the log) exactly as every `*_portable` domain helper
    /// does, not from a list the caller kept from before the inserts.
    /// The log is removed only after the blob below is current.
    ///
    /// Also keeps the companion blob at `<path>.records` current with
    /// `records`: its header fingerprint is compared against `records`
    /// first, and only if they differ (a changed dataset, a missing or
    /// foreign file, a blob carrying another record type's schema tag or
    /// the untagged version-1 layout, a directory written before the blob
    /// existed — `SCHTAG-FR-004`) is the blob re-encoded and — after the
    /// mmap file has opened and
    /// reconciled successfully — rewritten in place. The common reopen
    /// with the same dataset never writes (`STORAGE-015-FR-003`).
    ///
    /// # Errors
    ///
    /// Returns [`DurabilityError::Io`] if `path` doesn't exist, can't be
    /// mapped, a new slot can't be appended, or a stale companion blob
    /// can't be rewritten; [`DurabilityError::InvalidMagic`]
    /// or [`DurabilityError::SchemaVersionMismatch`] if the file's header
    /// doesn't check out — see this module's own doc comment. Either
    /// header failure returns before any slot data is read.
    /// [`DurabilityError::Serde`] if a stale blob's records can't be
    /// serialized.
    pub fn open(records: Vec<R>, path: &Path) -> Result<Self, DurabilityError> {
        Self::refuse_segment_layout(path)?;
        // `INS-FR-004`: fold the insert log into the record set first, so
        // the blob rewrite below (which fires whenever the set differs
        // from the blob) covers every runtime insert since the last
        // fold, and the log can then be cleared.
        let log = insert_log::log_path(path);
        let records = Self::merge_log(records, insert_log::read_entries(&log, R::SCHEMA_TAG)?);
        let companion = blob_path(path);
        let stale_blob = {
            let blob = GenericRecordBlob::new(&records);
            if blob.is_current_at(&companion) {
                None
            } else {
                Some(blob.encode()?)
            }
        };
        let indexes = Self::build_indexes(&records);

        // First pass: check the header, then (only once it checks out)
        // read every *committed* (id, value) pair, keyed by id — the
        // reconciliation step the record-identity-keying fix added. A
        // slot whose marker byte isn't `COMMITTED` (never reached, or a
        // crash landed before its marker write) is skipped there entirely
        // — see module docs — so it falls through reconciliation below
        // exactly as if it had never been persisted, rather than handing
        // a torn id/value pair to a caller. A trailing partial slot
        // (fewer than `slot_width` bytes left) is ignored, the same
        // permissive-truncation convention this crate's WAL reader
        // (`durability::read_wal_entries`) already follows.
        let mut file = SlotFile::open(path)?;
        let persisted = file.committed_pairs();

        // Reconcile: every record in `records` either already has a
        // persisted slot (reuse its position) or doesn't (append a fresh
        // one for it, in `records`' own order — deterministic, not
        // HashMap-iteration-order-dependent). A persisted id with no
        // matching record in `records` is simply never added to
        // `position_index` — see module docs' "stale" case. A missing
        // record's position is *not* computed here at all — it's whatever
        // `SlotFile::append_committed_slots` reports back from the write
        // that actually landed it (see module docs' "next free slot" race
        // section for why that distinction is the entire fix).
        let mut position_index = HashMap::with_capacity(records.len());
        let mut missing: Vec<&R> = Vec::new();
        for record in &records {
            match persisted.get(&record.id()) {
                Some(&(position, _)) => {
                    position_index.insert(record.id(), position);
                }
                None => missing.push(record),
            }
        }

        if !missing.is_empty() {
            let positions = file.append_committed_slots(
                missing
                    .iter()
                    .map(|record| (record.id(), record.scannable_value())),
            )?;
            for (record, position) in missing.iter().zip(positions) {
                position_index.insert(record.id(), position);
            }
        }

        // Only now that the mmap file has opened and reconciled cleanly:
        // an error above must never replace a valid blob with one
        // describing a store this call failed to produce.
        if let Some(encoded) = stale_blob {
            encoded.write(&companion)?;
        }
        // Only now that the blob holds every logged record: a fold that
        // stops between these two steps leaves log entries the blob
        // already has, which `merge_log` skips by id on the next open.
        insert_log::clear(&log)?;

        Ok(Self {
            bodies: Bodies::Map {
                records: indexes.records,
                log: insert_log::Appender::new(insert_log::log_path(path)),
            },
            index: indexes.index,
            position_index,
            file,
            log_sync: LogSync::Now,
            unsynced: false,
            _marker: PhantomData,
        })
    }

    /// `INS-FR-004`/`REP-FR-003`: `records`, with every `logged` record
    /// applied in log order — an id `records` does not hold is appended;
    /// an id it does hold (a replacement, `REP-FR-002`, or a blob already
    /// rewritten but not yet cleared of its log) has its record
    /// **overwritten in place**, position kept. The log is the later
    /// fact, so it wins; a replay of an entry the blob already carries
    /// is a no-op, which is what keeps a fold idempotent.
    fn merge_log(mut records: Vec<R>, logged: Vec<LogEntry<R, R::Id>>) -> Vec<R> {
        if logged.is_empty() {
            return records;
        }
        let mut position_of: HashMap<R::Id, usize> = records
            .iter()
            .enumerate()
            .map(|(i, record)| (record.id(), i))
            .collect();
        for entry in logged {
            match entry {
                LogEntry::Item(record) => match position_of.get(&record.id()) {
                    Some(&i) => records[i] = record,
                    None => {
                        position_of.insert(record.id(), records.len());
                        records.push(record);
                    }
                },
                // `DEL-FR-004`: a tombstone removes the record it names;
                // a tombstone for an id nothing holds (a replayed fold)
                // is a no-op. Positions after it shift down by one.
                LogEntry::Tombstone(id) => {
                    if let Some(i) = position_of.remove(&id) {
                        records.remove(i);
                        for position in position_of.values_mut() {
                            if *position > i {
                                *position -= 1;
                            }
                        }
                    }
                }
            }
        }
        records
    }

    /// Whether [`Self::compact`] would reclaim anything: the insert log
    /// holds entries not yet folded, or the slot file holds slots of
    /// deleted records. Cheap, unlike `compact`, which always rewrites the
    /// blob and the slot file; a caller compacting on a timer checks this
    /// first.
    pub fn needs_compaction(&self) -> bool {
        if !self.is_gapless() {
            return true;
        }
        match &self.bodies {
            Bodies::Map { .. } => insert_log::log_path(self.file.path()).exists(),
            Bodies::Segments(heap) => heap.needs_compaction(),
        }
    }

    /// Whether a [`GroupCommit`] is open: writes are not synced until its
    /// `commit`.
    pub fn is_sync_deferred(&self) -> bool {
        self.log_sync == LogSync::Deferred
    }

    /// Make `record` durable as its id's live body, synced as the open
    /// [`GroupCommit`] (if any) says: an insert-log entry on the map
    /// layout, a segment put on the segment layout.
    fn log_record(&mut self, record: &R) -> Result<(), DurabilityError> {
        let when = self.log_sync;
        match &mut self.bodies {
            Bodies::Map { log, .. } => log.append_record(record, when)?,
            Bodies::Segments(heap) => {
                heap.refuse_if_poisoned()?;
                heap.put(record.id(), &crate::codec::encode(record)?, when)?;
            }
        }
        self.unsynced |= when == LogSync::Deferred;
        Ok(())
    }

    /// Add one record at runtime (`INS-FR-002`, ADR-0046): refuse a
    /// duplicate id with nothing written; append the record to the
    /// insert log at `<path>.inserts` and `sync_data` it; append one
    /// committed `(id, value)` slot through the same `O_APPEND` path
    /// [`Self::open`] uses for a record it has never seen; then index
    /// it. `Ok` means the record is durable: a crash after the log entry
    /// landed and before the slot did is exactly the state `open`
    /// already reconciles (a record with no slot gets one appended).
    /// Reads see the record immediately — [`GetById`], [`FilterEq`],
    /// [`ScanField`], [`AllIds`] — and [`UpdateField`] works on it.
    ///
    /// The log grows by one entry per insert until the next [`Self::open`]
    /// folds it into the blob; there is no runtime compaction (see the
    /// design's Non-goals).
    ///
    /// # Errors
    ///
    /// Returns [`InsertError::Duplicate`] if `record.id()` already has a
    /// record; [`InsertError::Durability`] wrapping
    /// [`DurabilityError::Serde`] if the record can't be serialized or
    /// [`DurabilityError::Io`] if the log or slot append fails. On the
    /// segment layout a slot append that fails after the segment put
    /// returns [`DurabilityError::Poisoned`] and poisons the store until
    /// reopen (see `poison_after_logged_write`).
    pub fn insert(&mut self, record: R) -> Result<(), InsertError<R::Id>> {
        let id = record.id();
        if self.contains(&id) {
            return Err(InsertError::Duplicate(id));
        }
        self.log_record(&record)?;
        let position = match self.append_slot(id, record.scannable_value()) {
            Ok(position) => position,
            Err(error) => return Err(self.poison_after_logged_write(error).into()),
        };
        self.index
            .entry(record.indexed_value().clone())
            .or_default()
            .push(id);
        self.position_index.insert(id, position);
        if let Bodies::Map { records, .. } = &mut self.bodies {
            records.insert(id, Box::new(record));
        }
        Ok(())
    }

    /// Append one committed slot for a record whose body is already
    /// logged, returning its position.
    fn append_slot(&mut self, id: R::Id, value: R::ScanValue) -> Result<usize, DurabilityError> {
        #[cfg(feature = "test-support")]
        if crate::test_support::take_fault(|fault| {
            fault == crate::test_support::Fault::InsertAfterLog
        })
        .is_some()
        {
            return Err(DurabilityError::Io(std::io::Error::other(
                "injected interruption after record append",
            )));
        }
        let positions = self.file.append_committed_slots([(id, value)])?;
        positions.first().copied().ok_or_else(|| {
            DurabilityError::Io(std::io::Error::other("slot append reported no position"))
        })
    }

    /// `error` failed a write after its body was logged. On the segment
    /// layout the heap's key directory already holds the id while the
    /// slot and equality indexes do not, so the heap is poisoned: every
    /// later write refuses until a reopen reconciles the slot file from
    /// the live bodies, as it does after a crash at this point. The map
    /// layout publishes nothing until the write completes, so it is left
    /// as it was.
    fn poison_after_logged_write(&self, error: DurabilityError) -> DurabilityError {
        match &self.bodies {
            Bodies::Map { .. } => error,
            Bodies::Segments(heap) => {
                heap.poison(format!("slot write failed after its segment put: {error}"))
            }
        }
    }

    /// Replace one record whole at runtime (`REP-FR-002`, ADR-0049):
    /// refuse an unknown id with nothing written; append the new version
    /// to the insert log at `<path>.inserts` and `sync_data` it (the
    /// fold in [`Self::open`] applies it over the blob's copy by id); write
    /// the new scannable value into the record's existing slot in place;
    /// move the id from its old index bucket to the new one; then swap
    /// the record. `Ok` means the new version is durable.
    ///
    /// **The one window, named**: the log entry lands before the slot
    /// write, so a crash between them leaves every field but the
    /// scannable one replaced — the next `open` folds the log, keeps the
    /// slot's value (a slot is authoritative for its field, exactly as
    /// after an [`UpdateField`]), and never notices. A slot-first order
    /// would leave the opposite partial state; neither is worse than an
    /// `UpdateField` that landed and a `replace` that did not.
    ///
    /// # Errors
    ///
    /// Returns [`ReplaceError::NotFound`] if `record.id()` has no record;
    /// [`ReplaceError::Durability`] wrapping [`DurabilityError::Serde`]
    /// if the record can't be serialized or [`DurabilityError::Io`] if
    /// the log append fails.
    pub fn replace(&mut self, record: R) -> Result<(), ReplaceError<R::Id>> {
        let id = record.id();
        let old_value = match self.body(&id)? {
            Some(old) => old.indexed_value().clone(),
            None => return Err(ReplaceError::NotFound(id)),
        };
        let position = *self
            .position_index
            .get(&id)
            .ok_or(ReplaceError::NotFound(id))?;
        self.log_record(&record)?;
        #[cfg(feature = "test-support")]
        if crate::test_support::take_fault(|fault| {
            fault == crate::test_support::Fault::ReplaceAfterLog
        })
        .is_some()
        {
            let error = DurabilityError::Io(std::io::Error::other(
                "injected interruption after record append",
            ));
            return Err(self.poison_after_logged_write(error).into());
        }
        self.file.write_value(position, record.scannable_value());
        let new_value = record.indexed_value().clone();
        if old_value != new_value {
            if let Some(bucket) = self.index.get_mut(&old_value) {
                bucket.retain(|other| *other != id);
                if bucket.is_empty() {
                    self.index.remove(&old_value);
                }
            }
            self.index.entry(new_value).or_default().push(id);
        }
        if let Bodies::Map { records, .. } = &mut self.bodies {
            records.insert(id, Box::new(record));
        }
        Ok(())
    }

    /// Remove one record at runtime (`DEL-FR-002`, ADR-0051): refuse an
    /// unknown id with nothing written; append a tombstone to the insert
    /// log at `<path>.inserts` and `sync_data` it (the fold in
    /// [`Self::open`] removes the record from the blob); clear the slot's
    /// marker so the next open skips it and the fast scan path stands
    /// down; drop the id from the index bucket, the position index, and
    /// the record map. `Ok` means the deletion is durable. The slot's
    /// bytes stay in the file (no compaction); a later insert of the same
    /// id appends a fresh slot and a later log entry, both of which win.
    ///
    /// # Errors
    ///
    /// Returns [`DeleteError::NotFound`] if `id` has no record;
    /// [`DeleteError::Durability`] if the tombstone can't be written.
    pub fn delete(&mut self, id: R::Id) -> Result<(), DeleteError<R::Id>> {
        let Some(record) = self.body(&id)? else {
            return Err(DeleteError::NotFound(id));
        };
        let indexed = record.indexed_value().clone();
        let position = *self
            .position_index
            .get(&id)
            .ok_or(DeleteError::NotFound(id))?;
        let when = self.log_sync;
        match &mut self.bodies {
            Bodies::Map { log, .. } => log.append_tombstone(R::SCHEMA_TAG, &id, when)?,
            Bodies::Segments(heap) => {
                heap.refuse_if_poisoned()?;
                heap.remove(id, when)?;
            }
        }
        self.unsynced |= when == LogSync::Deferred;
        self.file.clear_marker(position);
        if let Some(bucket) = self.index.get_mut(&indexed) {
            bucket.retain(|other| *other != id);
            if bucket.is_empty() {
                self.index.remove(&indexed);
            }
        }
        self.position_index.remove(&id);
        if let Bodies::Map { records, .. } = &mut self.bodies {
            records.remove(&id);
        }
        Ok(())
    }

    /// Compact in place (`CMP-FR-002`, ADR-0052): rewrite the companion
    /// blob from the live record set — each record carrying its slot's
    /// current scannable value, so the blob is self-consistent — then
    /// rewrite the slot file gaplessly in the live records' position
    /// order (retired slots gone), then remove the insert log. That
    /// order is what makes a crash anywhere in it safe: a blob written
    /// but a slot file not yet replaced reopens through the old slot
    /// file and a fold of the still-present log (idempotent); a slot
    /// file replaced but a log not yet removed folds the log once more
    /// (idempotent). Nothing a reader sees changes; `is_gapless` is true
    /// again afterwards, so the fast scan path returns.
    ///
    /// # Errors
    ///
    /// [`DurabilityError::Serde`] if the record set can't be serialized,
    /// [`DurabilityError::Io`] if a file can't be written, renamed,
    /// mapped, or removed.
    pub fn compact(&mut self) -> Result<CompactionReport, DurabilityError> {
        let records = match &mut self.bodies {
            Bodies::Map { records, log } => {
                // Sync any deferred entries and drop the handle before
                // anything is rewritten, so a failure here leaves the
                // store exactly as it was.
                log.close()?;
                &*records
            }
            Bodies::Segments(_) => return self.compact_segments(),
        };
        let path = self.file.path().to_path_buf();
        let log = insert_log::log_path(&path);
        let log_entries_folded = insert_log::read_entries::<R, R::Id>(&log, R::SCHEMA_TAG)?.len();
        let mut ordered: Vec<(usize, R::Id)> = self
            .position_index
            .iter()
            .map(|(id, position)| (*position, *id))
            .collect();
        ordered.sort_unstable_by_key(|(position, _)| *position);
        let records: Vec<R> = ordered
            .iter()
            .filter_map(|(position, id)| {
                let mut record = R::clone(records.get(id)?);
                record.set_scannable_value(self.file.read_value(*position));
                Some(record)
            })
            .collect();
        let slots_before = self.file.slot_count();
        GenericRecordBlob::new(&records)
            .encode()?
            .write(&blob_path(&path))?;
        self.file.rewrite(
            records
                .iter()
                .map(|record| (record.id(), record.scannable_value())),
        )?;
        // The slot file is gapless now: the positions must follow before
        // any later step can fail, or reads would use the old layout.
        self.position_index = records
            .iter()
            .enumerate()
            .map(|(position, record)| (record.id(), position))
            .collect();
        insert_log::clear(&log)?;
        // Every deferred entry is in the blob now, which the rewrite synced.
        self.unsynced = false;
        Ok(CompactionReport {
            records: records.len(),
            slots_reclaimed: slots_before - records.len(),
            log_entries_folded,
            edge_logs_folded: 0,
            ..CompactionReport::default()
        })
    }

    /// [`Self::compact`] on the segment layout (design §7.8): compact every
    /// candidate segment, one at a time, then rewrite the slot file
    /// gaplessly in position order and rebuild `position_index` right
    /// after (#1355's ordering).
    ///
    /// # Errors
    ///
    /// A segment read, write or sync failure, or a slot-file rewrite
    /// failure.
    fn compact_segments(&mut self) -> Result<CompactionReport, DurabilityError> {
        let Bodies::Segments(heap) = &mut self.bodies else {
            return Ok(CompactionReport::default());
        };
        heap.sync()?;
        let reclaimed = heap.compact()?;
        let mut ordered: Vec<(usize, R::Id)> = self
            .position_index
            .iter()
            .map(|(id, position)| (*position, *id))
            .collect();
        ordered.sort_unstable_by_key(|(position, _)| *position);
        let slots: Vec<(R::Id, R::ScanValue)> = ordered
            .iter()
            .map(|(position, id)| (*id, self.file.read_value(*position)))
            .collect();
        let slots_before = self.file.slot_count();
        self.file.rewrite(slots.iter().copied())?;
        self.position_index = slots
            .iter()
            .enumerate()
            .map(|(position, (id, _))| (*id, position))
            .collect();
        self.unsynced = false;
        Ok(CompactionReport {
            records: slots.len(),
            slots_reclaimed: slots_before - slots.len(),
            segments_compacted: reclaimed.segments,
            bytes_reclaimed: reclaimed.bytes,
            ..CompactionReport::default()
        })
    }

    /// The record set persisted in the companion blob at `<path>.records`,
    /// in the order it was written, followed by every record the insert
    /// log at `<path>.inserts` holds that the blob does not, in log order
    /// (`INS-FR-004`) — the `Vec<R>` a later [`Self::open`]
    /// (or a relationship layer built above the store, which needs that
    /// order to be deterministic) would otherwise have had to be handed
    /// by the caller. Reads only the blob and the log; never touches the
    /// mmap file, never writes anything.
    ///
    /// # Errors
    ///
    /// Returns [`DurabilityError::RecordBlobUnreadable`], naming the
    /// companion path, if the blob is missing, isn't one (wrong magic —
    /// a `ProductionStore` companion included), was written by an
    /// incompatible version, carries another record type's schema tag
    /// (`SCHTAG-FR-003` — the error names both the expected tag and the
    /// hash found), doesn't decode, or doesn't match its own header
    /// fingerprint (`STORAGE-015-FR-005`).
    pub fn read_portable_records(path: &Path) -> Result<Vec<R>, DurabilityError> {
        Self::refuse_segment_layout(path)?;
        let persisted = record_blob::read(&blob_path(path))?;
        let logged = insert_log::read_entries(&insert_log::log_path(path), R::SCHEMA_TAG)?;
        Ok(Self::merge_log(persisted, logged))
    }

    /// [`Self::read_portable_records`], after checking the mmap file's
    /// header without mapping it or opening it for writing
    /// ([`super::slot_file::check_header`]). For a read-only reader that
    /// must refuse any header [`Self::open`]'s header validation refuses,
    /// while writing nothing. This is header parity only, not equivalence
    /// with [`Self::open`]: the slots are not read or mapped, no write
    /// access is needed, and `open`'s mapping and reconciliation are not
    /// attempted, so a table `open` refuses for those reasons can still
    /// read here.
    ///
    /// # Errors
    ///
    /// [`DurabilityError::Io`] if the mmap file can't be read,
    /// [`DurabilityError::InvalidMagic`] or
    /// [`DurabilityError::SchemaVersionMismatch`] if its header doesn't
    /// check out, else everything [`Self::read_portable_records`] returns.
    pub fn read_checked_records(path: &Path) -> Result<Vec<R>, DurabilityError> {
        super::slot_file::check_header(path)?;
        Self::read_portable_records(path)
    }

    /// Every live record of the map-layout store at `path`, each overlaid
    /// with its slot's committed scannable value, which is what
    /// [`Self::open_portable`] would serve: the blob and insert log through
    /// [`Self::read_checked_records`], the slots read without mapping or
    /// writing anything. A record with no committed slot keeps its own
    /// value, as `open`'s reconciliation gives it. Writes nothing, so
    /// migration can read a source it must leave untouched (paged-records
    /// design §11 step 2).
    ///
    /// # Errors
    ///
    /// Everything [`Self::read_checked_records`] returns.
    pub(crate) fn read_overlaid_records(path: &Path) -> Result<Vec<R>, DurabilityError> {
        let mut records = Self::read_checked_records(path)?;
        let slots = SlotFile::<R::Id, R::ScanValue>::read_committed_pairs(path)?;
        for record in &mut records {
            if let Some(&(_, value)) = slots.get(&record.id()) {
                record.set_scannable_value(value);
            }
        }
        Ok(records)
    }

    /// Reopen a store from its two files alone — exactly
    /// `open(read_portable_records(path)?, path)`. Because the records
    /// come from the blob itself, `open`'s currency check always passes
    /// and nothing is rewritten (`STORAGE-015-FR-004`).
    ///
    /// # Errors
    ///
    /// Everything [`Self::read_portable_records`] and [`Self::open`] can
    /// return.
    pub fn open_portable(path: &Path) -> Result<Self, DurabilityError> {
        Self::open(Self::read_portable_records(path)?, path)
    }
    /// A new, empty store at `path` with its bodies in segments (design
    /// §7.2), under the writer lock `lock`, which it keeps. Crate-private:
    /// only [`super::segment_store::SegmentStore`] hands one out.
    ///
    /// # Errors
    ///
    /// [`DurabilityError::InvalidOptions`] for an out-of-range
    /// `segment_bytes`; [`DurabilityError::Io`] when a file of the store
    /// already exists or cannot be created.
    pub(crate) fn create_segments_locked(
        path: &Path,
        segment_bytes: u32,
        lock: crate::dir_lock::DirLock,
    ) -> Result<Self, DurabilityError> {
        let log_exists = super::segment_log::exists(path)?;
        // A slot file whose header never landed counts as absent only
        // beside a segment log: then it is an interrupted create's.
        let slots_exist = path.exists() && !(log_exists && slot_header_is_torn(path)?);
        if blob_path(path).exists() || slots_exist {
            return Err(DurabilityError::Io(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("a store already exists at {}", path.display()),
            )));
        }
        if log_exists {
            // An earlier create published the first segment and stopped
            // before the slot file was whole: finish it, as open does.
            // Open rebuilds a missing or torn slot file only when the log
            // holds no entry, so nothing is ever reset.
            return Self::open_segments_locked(path, segment_bytes, lock);
        }
        // The segment first, then the slot file. A create that stops
        // between them leaves an entry-free log and no slot file, which
        // `open_segments_locked` (and a retried create) completes.
        let heap = SegmentHeap::create(path, R::SCHEMA_TAG, segment_bytes, lock)?;
        let file = SlotFile::create(path, std::iter::empty())?;
        Ok(Self {
            bodies: Bodies::Segments(heap),
            index: HashMap::new(),
            position_index: HashMap::new(),
            file,
            log_sync: LogSync::Now,
            unsynced: false,
            _marker: PhantomData,
        })
    }

    /// Reopen the segment store at `path` under `lock` (design §7.7): the
    /// heap builds its key directory, then one pass over the live bodies
    /// builds the equality index and reconciles the slot file by id, as
    /// [`Self::open`] does for the map layout.
    ///
    /// # Errors
    ///
    /// [`DurabilityError::NeedsMigration`] when `path` holds the map
    /// layout; everything the heap's open and the slot file's open can
    /// return.
    pub(crate) fn open_segments_locked(
        path: &Path,
        segment_bytes: u32,
        lock: crate::dir_lock::DirLock,
    ) -> Result<Self, DurabilityError> {
        if !super::segment_log::exists(path)? {
            if blob_path(path).exists() {
                return Err(DurabilityError::NeedsMigration {
                    path: path.to_path_buf(),
                });
            }
            return Err(DurabilityError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("no segment store at {}", path.display()),
            )));
        }
        let heap = SegmentHeap::<R::Id>::open(path, R::SCHEMA_TAG, segment_bytes, lock)?;
        let mut index: HashMap<R::IndexValue, Vec<R::Id>> = HashMap::new();
        let mut live: Vec<(R::Id, R::ScanValue)> = Vec::with_capacity(heap.len());
        heap.for_each(&mut |_, payload| {
            let record: R = crate::codec::decode(&payload)?;
            index
                .entry(record.indexed_value().clone())
                .or_default()
                .push(record.id());
            live.push((record.id(), record.scannable_value()));
            Ok(())
        })?;
        let mut file = if path.exists() {
            Self::open_slots_after_create(path, heap.has_no_entries())?
        } else if heap.has_no_entries() {
            // A create that stopped after publishing the first segment and
            // before the slot file: no write ever happened, so the empty
            // slot file it would have made is the whole recovery.
            SlotFile::create(path, std::iter::empty())?
        } else {
            return Err(DurabilityError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "segment store at {} holds entries but its slot file is missing; \
                     recovery required: restore from backup (ADR-0065/0070)",
                    path.display()
                ),
            )));
        };
        let persisted = file.committed_pairs();
        let mut position_index = HashMap::with_capacity(live.len());
        let mut missing = Vec::new();
        for &(id, value) in &live {
            match persisted.get(&id) {
                Some(&(position, _)) => {
                    position_index.insert(id, position);
                }
                None => missing.push((id, value)),
            }
        }
        if !missing.is_empty() {
            let positions = file.append_committed_slots(missing.iter().copied())?;
            for ((id, _), position) in missing.iter().zip(positions) {
                position_index.insert(*id, position);
            }
        }
        Ok(Self {
            bodies: Bodies::Segments(heap),
            index,
            position_index,
            file,
            log_sync: LogSync::Now,
            unsynced: false,
            _marker: PhantomData,
        })
    }

    /// Open the slot file of a segment store. When the heap holds no
    /// entry, a header that is not a slot file's at all (empty, short or
    /// zero-filled: a create that stopped inside [`SlotFile::create`]
    /// before its header landed) is rebuilt as the empty slot file that
    /// create would have made; no write ever happened, so nothing is lost.
    /// A schema-version mismatch is a real slot file from another build
    /// and is never rebuilt.
    fn open_slots_after_create(
        path: &Path,
        heap_is_empty: bool,
    ) -> Result<SlotFile<R::Id, R::ScanValue>, DurabilityError> {
        match SlotFile::open(path) {
            Err(DurabilityError::InvalidMagic) if heap_is_empty => {
                SlotFile::create(path, std::iter::empty())
            }
            result => result,
        }
    }

    /// The segment heap's numbers for the server's metrics (design §8.5);
    /// `None` on the map layout.
    pub(crate) fn heap_stats(&self) -> Option<super::segment_log::heap::HeapStats> {
        match &self.bodies {
            Bodies::Map { .. } => None,
            Bodies::Segments(heap) => Some(heap.stats()),
        }
    }

    /// Clean close: flush the slots and sync, and on the segment layout
    /// write the active segment's hint (design §8.2). The segment layout
    /// syncs its data before the slots, as [`Flush::flush`] does, and
    /// writes the hint only after both succeeded. Dropping a store without
    /// this is safe; the next open just scans the active segment.
    ///
    /// # Errors
    ///
    /// A sync or flush failure.
    pub(crate) fn close(self) -> Result<(), DurabilityError> {
        match &self.bodies {
            // The map layout's order is unchanged.
            Bodies::Map { .. } => self.file.flush()?,
            // Segment data durable first, then the slots (design §8.1),
            // and the hint only once both succeeded.
            Bodies::Segments(_) => self.sync_bodies_then_slots()?,
        }
        match self.bodies {
            Bodies::Map { mut log, .. } => log.close(),
            Bodies::Segments(heap) => heap.close(),
        }
    }

    /// The store's own path: its slot file, the prefix every other file
    /// of the store hangs off.
    pub(crate) fn slot_path(&self) -> &Path {
        self.file.path()
    }

    /// [`Self::close`] on the segment layout, handing back the writer lock
    /// the heap held, for [`super::segment_store::SegmentStore`]'s reopen
    /// (design §11 step 5).
    ///
    /// # Errors
    ///
    /// A sync or flush failure; [`DurabilityError::LayoutMismatch`] on the
    /// map layout, which holds no lock.
    pub(crate) fn close_keeping_lock(self) -> Result<crate::dir_lock::DirLock, DurabilityError> {
        self.file.flush()?;
        match self.bodies {
            Bodies::Map { .. } => Err(DurabilityError::LayoutMismatch {
                path: self.file.path().to_path_buf(),
            }),
            Bodies::Segments(heap) => heap.close_keeping_lock(),
        }
    }

    /// Where `id`'s body ends on the segment layout: its segment number
    /// and the byte just past its payload. Tests corrupt a body through it.
    #[cfg(test)]
    pub(crate) fn body_end(&self, id: &R::Id) -> Option<(u32, u64)> {
        match &self.bodies {
            Bodies::Map { .. } => None,
            Bodies::Segments(heap) => heap.entry_end(id),
        }
    }

    /// [`SegmentHeap::misdirect`], for PAGED-T2's identity cases.
    #[cfg(test)]
    pub(crate) fn misdirect_body(&mut self, id: &R::Id, other: Option<&R::Id>) {
        if let Bodies::Segments(heap) = &mut self.bodies {
            heap.misdirect(id, other);
        }
    }

    /// Seal the active segment now; a no-op on the map layout. Tests use
    /// it to set up compaction.
    ///
    /// # Errors
    ///
    /// As a seal inside an append.
    #[cfg(test)]
    pub(crate) fn seal_active_segment(&self) -> Result<(), DurabilityError> {
        match &self.bodies {
            Bodies::Map { .. } => Ok(()),
            Bodies::Segments(heap) => heap.seal(),
        }
    }

    /// [`SegmentHeap::accounted_segments`]; empty on the map layout.
    #[cfg(all(test, feature = "test-support"))]
    pub(crate) fn accounted_segments(&self) -> Vec<u32> {
        match &self.bodies {
            Bodies::Map { .. } => Vec::new(),
            Bodies::Segments(heap) => heap.accounted_segments(),
        }
    }

    /// Refuse to open a segment store as the map layout (design §7.2).
    fn refuse_segment_layout(path: &Path) -> Result<(), DurabilityError> {
        if super::segment_log::exists(path)? {
            return Err(DurabilityError::LayoutMismatch {
                path: path.to_path_buf(),
            });
        }
        Ok(())
    }
}

impl<R, IndexMarker, ScanMarker> GetById<R> for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    /// Write-through consistent with `UpdateField::update`: the returned
    /// record's scannable field always reflects the live mapped value, not
    /// whatever `records` held at construction time — see this module's
    /// doc comment on why `set_scannable_value` exists.
    ///
    /// On the segment layout a read can fail, and this infallible path
    /// answers `None` for it. That path is unreachable from outside the
    /// crate: a segment-bodied store is only handed out inside
    /// [`super::segment_store::SegmentStore`], which does not implement
    /// `GetById`. A failed read still counts and poisons the store, so
    /// the next write reports it.
    fn get(&self, id: R::Id) -> Option<R> {
        self.read_overlaid(&id).ok().flatten()
    }
}

impl<R, IndexMarker, ScanMarker> AllIds<R> for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker> + ScannableField<ScanMarker>,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    /// `records` is the logical, up-to-date record set regardless of the
    /// underlying slot file's gapless/non-gapless layout — the same
    /// source `get`'s own lookup already reads.
    fn all_ids(&self) -> Vec<R::Id> {
        match &self.bodies {
            Bodies::Map { records, .. } => records.keys().copied().collect(),
            Bodies::Segments(heap) => heap.ids().copied().collect(),
        }
    }

    fn id_count(&self) -> usize {
        match &self.bodies {
            Bodies::Map { records, .. } => records.len(),
            Bodies::Segments(heap) => heap.len(),
        }
    }
}

/// Exact on the map layout: every body is in memory, so a read cannot
/// fail (paged-records design §8.4).
impl<R, IndexMarker, ScanMarker> TryGetById<R> for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    fn try_get(&self, id: R::Id) -> Result<Option<R>, DurabilityError> {
        self.read_overlaid(&id)
    }
}

/// The default pass (`all_ids` + `try_get`); the segment layout will
/// override it with a sequential read of each segment (design §7.7).
impl<R, IndexMarker, ScanMarker> ForEachRecord<R> for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    fn for_each_overlaid(
        &self,
        f: &mut dyn FnMut(R) -> Result<(), DurabilityError>,
    ) -> Result<(), DurabilityError> {
        let Bodies::Segments(heap) = &self.bodies else {
            return for_each_by_id(self, f);
        };
        heap.for_each(&mut |_, payload| {
            let record: R = crate::codec::decode(&payload)?;
            match self.overlaid(record) {
                Some(record) => f(record),
                None => Ok(()),
            }
        })
    }
}

impl<R, IndexMarker, ScanMarker> FilterEq<R, IndexMarker>
    for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    fn filter_eq(&self, value: &R::IndexValue) -> Vec<R::Id> {
        self.index.get(value).cloned().unwrap_or_default()
    }
}

impl<R, IndexMarker, ScanMarker> ScanField<R, ScanMarker>
    for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    /// The bulk `chunks_exact` fast path `MmapAgeStore::scan_ages`'s own
    /// `PRODUCTION-DEFAULT` diagnosis established (25-32x over one
    /// `read_value` call per position, `RESULTS.md`'s `## Production
    /// recommendation` section) still applies whenever every slot in the
    /// file is live (`is_gapless`) — the common case, and the only case
    /// the original benchmark measured. Once a stale record's slot can
    /// outlive it (see module docs), a blind full-file scan would leak
    /// that removed record's value into the result, so the gapped case
    /// falls back to reading only the positions `position_index` says are
    /// actually live, sorted first for some locality rather than following
    /// `HashMap` iteration order — see this round's own report for the
    /// measured cost of that fallback path.
    fn scan(&self) -> Vec<R::ScanValue> {
        let id_width = R::Id::BYTE_WIDTH;
        let value_width = R::ScanValue::BYTE_WIDTH;
        let slot_width = SlotFile::<R::Id, R::ScanValue>::slot_width();
        if self.is_gapless() {
            // `slot_bytes` skips the header — everything from here on is
            // slot data. `is_gapless` (see its own doc comment) already
            // guarantees every slot in this range is committed, via the
            // same pigeonhole argument: an uncommitted slot is never in
            // `position_index`, so if every slot *were* accounted for
            // here despite one being uncommitted, `position_index` would
            // be short by exactly that slot and this fast path wouldn't
            // have been taken at all. `[id_width..id_width + value_width]`
            // stops short of the trailing marker byte — it's never part
            // of a value.
            return self
                .file
                .slot_bytes()
                .chunks_exact(slot_width)
                .map(|slot| R::ScanValue::read_le(&slot[id_width..id_width + value_width]))
                .collect();
        }
        let mut positions: Vec<usize> = self.position_index.values().copied().collect();
        positions.sort_unstable();
        positions
            .into_iter()
            .map(|position| self.file.read_value(position))
            .collect()
    }
}

impl<R, IndexMarker, ScanMarker> UpdateField<R, ScanMarker>
    for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    /// A poisoned segment store refuses the write before touching the
    /// slot. `NotFound` cannot carry the poison, so it reports the id
    /// (paged-records design §8.4); the store's next fallible write, or
    /// `SegmentStore::is_poisoned`, names the cause.
    fn update(&mut self, id: R::Id, value: R::ScanValue) -> Result<(), NotFound<R::Id>> {
        if let Bodies::Segments(heap) = &self.bodies {
            if heap.is_poisoned() {
                return Err(NotFound(id));
            }
        }
        let position = *self.position_index.get(&id).ok_or(NotFound(id))?;
        self.file.write_value(position, value);
        Ok(())
    }
}

impl<R, IndexMarker, ScanMarker> Insert<R> for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned
        + SchemaTag,
    R::Id: MmapFieldValue + Serialize + DeserializeOwned,
    R::ScanValue: MmapFieldValue,
{
    /// `INS-FR-002` — the inherent [`GenericMmapStore::insert`], reached
    /// through the trait every composition layer forwards.
    fn insert(&mut self, record: R) -> Result<(), InsertError<R::Id>> {
        GenericMmapStore::insert(self, record)
    }
}

impl<R, IndexMarker, ScanMarker> Replace<R> for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned
        + SchemaTag,
    R::Id: MmapFieldValue + Serialize + DeserializeOwned,
    R::ScanValue: MmapFieldValue,
{
    fn replace(&mut self, record: R) -> Result<(), ReplaceError<R::Id>> {
        GenericMmapStore::replace(self, record)
    }
}

impl<R, IndexMarker, ScanMarker> Delete<R> for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned
        + SchemaTag,
    R::Id: MmapFieldValue + Serialize + DeserializeOwned,
    R::ScanValue: MmapFieldValue,
{
    fn delete(&mut self, id: R::Id) -> Result<(), DeleteError<R::Id>> {
        GenericMmapStore::delete(self, id)
    }
}

impl<R, IndexMarker, ScanMarker> Compact for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned
        + SchemaTag,
    R::Id: MmapFieldValue + Serialize + DeserializeOwned,
    R::ScanValue: MmapFieldValue,
{
    fn compact(&mut self) -> Result<CompactionReport, DurabilityError> {
        GenericMmapStore::compact(self)
    }
}

impl<R, IndexMarker, ScanMarker> Flush for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    /// Force the mapped scannable field to physical disk (`msync`) —
    /// mirrors `MmapAgeStore::flush` exactly.
    ///
    /// On the segment layout the active segment is synced first, then the
    /// slots (design §8.1): a redo owner calls this before checkpointing.
    fn flush(&self) -> Result<(), DurabilityError> {
        self.sync_bodies_then_slots()
    }
}

/// Group commit covers both representations changed by a replacement. The
/// insert log is synced first and then the mapped slots are flushed. A redo
/// owner may retire its journal only after this method returns `Ok`; before
/// then the journal remains authoritative if either sync fails.
impl<R, IndexMarker, ScanMarker> GroupCommit for GenericMmapStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker> + ScannableField<ScanMarker>,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    fn defer_sync(&mut self) {
        self.log_sync = LogSync::Deferred;
    }

    fn commit(&mut self) -> Result<(), DurabilityError> {
        self.log_sync = LogSync::Now;
        if self.unsynced {
            match &mut self.bodies {
                Bodies::Map { log, .. } => log.sync()?,
                Bodies::Segments(heap) => heap.sync()?,
            }
            self.unsynced = false;
        }
        self.file.flush()?;
        Ok(())
    }
}

// Uses `order_customer::{Order, ...}` as its concrete test fixture (the
// generic machinery under test here has no domain of its own) — gated
// behind `research` the same way that module is, so a default (research
// off) `cargo test` still compiles cleanly; `cargo test --features
// research` (or `--all-features`) runs these.
#[cfg(all(test, feature = "research"))]
mod tests {
    use super::*;
    use crate::generic::order_customer::{Amount, Order, OrderStatus, Status};
    use employee_fixture::{Department, DepartmentField, Employee, SalaryCents};

    /// A second record type with the same slot shape as `Order` (a `Uuid`
    /// id, an `i64` scannable field) but a different schema tag: what the
    /// tag checks below must tell apart. The minimal slice of
    /// `rusty_multimodal_db`'s research `Employee` fixture these tests
    /// used before the engine was extracted (ADR-0124), with the same tag.
    mod employee_fixture {
        use crate::generic::traits::{IndexedField, Record, ScannableField, SchemaTag};
        use serde::{Deserialize, Serialize};
        use uuid::Uuid;

        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum Department {
            Engineering,
        }

        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        pub struct Employee {
            pub id: Uuid,
            pub name: String,
            pub department: Department,
            pub salary_cents: i64,
            pub manager_id: Option<Uuid>,
        }

        impl Record for Employee {
            type Id = Uuid;
            fn id(&self) -> Uuid {
                self.id
            }
        }

        impl SchemaTag for Employee {
            const SCHEMA_TAG: &'static str = "employee::Employee";
        }

        pub struct DepartmentField;
        impl IndexedField<DepartmentField> for Employee {
            type IndexValue = Department;
            fn indexed_value(&self) -> &Department {
                &self.department
            }
        }

        pub struct SalaryCents;
        impl ScannableField<SalaryCents> for Employee {
            type ScanValue = i64;
            fn scannable_value(&self) -> i64 {
                self.salary_cents
            }
            fn set_scannable_value(&mut self, value: i64) {
                self.salary_cents = value;
            }
        }
    }

    fn sample() -> Vec<Order> {
        vec![
            Order {
                id: uuid::Uuid::from_u128(1),
                customer_id: uuid::Uuid::from_u128(100),
                amount_cents: 2_500,
                status: OrderStatus::Shipped,
                created_at_unix_ms: 1_000,
                discount_cents: 0,
            },
            Order {
                id: uuid::Uuid::from_u128(2),
                customer_id: uuid::Uuid::from_u128(100),
                amount_cents: 4_200,
                status: OrderStatus::Pending,
                created_at_unix_ms: 2_000,
                discount_cents: 0,
            },
        ]
    }

    #[test]
    fn create_then_read_and_write() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_basic").unwrap();
        let path = dir.join("amount.mmap");
        let mut store = GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();

        assert_eq!(
            GetById::get(&store, uuid::Uuid::from_u128(1))
                .unwrap()
                .amount_cents,
            2_500
        );
        UpdateField::update(&mut store, uuid::Uuid::from_u128(1), 9_999).unwrap();
        assert_eq!(
            GetById::get(&store, uuid::Uuid::from_u128(1))
                .unwrap()
                .amount_cents,
            9_999
        );
        assert!(ScanField::scan(&store).contains(&9_999));

        assert!(matches!(
            UpdateField::update(&mut store, uuid::Uuid::from_u128(99), 1),
            Err(NotFound(_))
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flush_then_reopen_sees_the_written_value() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_roundtrip").unwrap();
        let path = dir.join("amount.mmap");

        {
            let mut store =
                GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
            UpdateField::update(&mut store, uuid::Uuid::from_u128(1), 77_000).unwrap();
            Flush::flush(&store).unwrap();
        }

        let reopened = GenericMmapStore::<Order, Status, Amount>::open(sample(), &path).unwrap();
        assert_eq!(
            GetById::get(&reopened, uuid::Uuid::from_u128(1))
                .unwrap()
                .amount_cents,
            77_000
        );
        assert_eq!(
            GetById::get(&reopened, uuid::Uuid::from_u128(2))
                .unwrap()
                .amount_cents,
            4_200
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn filter_eq_works_on_the_index_field() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_index").unwrap();
        let path = dir.join("amount.mmap");
        let store = GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();

        assert_eq!(
            FilterEq::filter_eq(&store, &OrderStatus::Shipped),
            vec![uuid::Uuid::from_u128(1)]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Baseline: a file written at [`SCHEMA_VERSION`] opens cleanly — the
    /// header check must not get in the way of the ordinary case.
    #[test]
    fn opening_a_file_at_the_current_schema_version_succeeds() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_header_baseline").unwrap();
        let path = dir.join("amount.mmap");
        {
            let store = GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
            Flush::flush(&store).unwrap();
        }

        let reopened = GenericMmapStore::<Order, Status, Amount>::open(sample(), &path);
        assert!(
            reopened.is_ok(),
            "a file written at the current schema version must open cleanly, got {:?}",
            reopened.err()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Poking a different version number into an otherwise-valid file's
    /// header is exactly the on-disk shape a real older (or newer)
    /// `SCHEMA_VERSION` would have produced — a reader can't tell the
    /// difference between "an old build wrote this" and this test's
    /// direct byte edit, which is the point: it proves the *detection*
    /// mechanism, not any particular history of the constant.
    #[test]
    fn opening_a_file_with_a_mismatched_schema_version_fails_distinctly() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_header_version").unwrap();
        let path = dir.join("amount.mmap");
        {
            let store = GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
            Flush::flush(&store).unwrap();
        }

        let bogus_version: u32 = SCHEMA_VERSION.wrapping_add(1);
        {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .unwrap();
            // SAFETY: same single-process exclusive-access assumption as
            // every other mapping in this module — this is a test-only
            // corruption of a file this same test just wrote and owns.
            let mut mmap = unsafe { MmapMut::map_mut(&file).unwrap() };
            bogus_version.write_le(&mut mmap[MAGIC.len()..HEADER_LEN]);
            mmap.flush().unwrap();
        }

        let result = GenericMmapStore::<Order, Status, Amount>::open(sample(), &path);
        match result.err() {
            Some(DurabilityError::SchemaVersionMismatch { found, expected }) => {
                assert_eq!(found, bogus_version);
                assert_eq!(expected, SCHEMA_VERSION);
            }
            other => panic!("expected SchemaVersionMismatch, got {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The other failure mode, kept distinct from a version mismatch: the
    /// magic bytes themselves don't match at all — not "an older version
    /// of this store," but "not this store's file to begin with." Only
    /// the magic is corrupted here, leaving the (already-correct) version
    /// bytes untouched — if this were ever misread as a version mismatch
    /// instead, that confusion is exactly what this test exists to catch.
    #[test]
    fn opening_a_file_with_the_wrong_magic_number_fails_distinctly_from_a_version_mismatch() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_header_magic").unwrap();
        let path = dir.join("amount.mmap");
        {
            let store = GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
            Flush::flush(&store).unwrap();
        }

        {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .unwrap();
            // SAFETY: see the version-mismatch test above.
            let mut mmap = unsafe { MmapMut::map_mut(&file).unwrap() };
            mmap[0..MAGIC.len()].copy_from_slice(&[0xFFu8; MAGIC.len()]);
            mmap.flush().unwrap();
        }

        let result = GenericMmapStore::<Order, Status, Amount>::open(sample(), &path);
        assert!(
            matches!(result, Err(DurabilityError::InvalidMagic)),
            "expected InvalidMagic, got {:?}",
            result.err()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A file too short to even contain a header must fail the same way a
    /// wrong-magic file does (there's no magic to compare at all) — a
    /// clean, typed error, not an out-of-bounds panic on the header slice.
    #[test]
    fn a_file_shorter_than_the_header_fails_as_invalid_magic_not_a_panic() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_header_short").unwrap();
        let path = dir.join("garbage.mmap");
        std::fs::write(&path, [0u8; 4]).unwrap(); // shorter than HEADER_LEN

        let result = GenericMmapStore::<Order, Status, Amount>::open(sample(), &path);
        assert!(
            matches!(result, Err(DurabilityError::InvalidMagic)),
            "expected InvalidMagic, got {:?}",
            result.err()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `read_checked_records` refuses every header `open` refuses, reads
    /// a good table like `read_portable_records`, and changes no byte of
    /// either file on the way: the read-only reader's contract.
    #[test]
    fn checked_records_refuse_a_bad_header_and_write_nothing() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_checked_read").unwrap();
        let path = dir.join("amount.mmap");
        {
            let store = GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
            Flush::flush(&store).unwrap();
        }
        let blob = blob_path(&path);
        let good = std::fs::read(&path).unwrap();
        let read = |p: &Path| GenericMmapStore::<Order, Status, Amount>::read_checked_records(p);

        let records = read(&path).unwrap();
        assert_eq!(records.len(), sample().len());
        assert_eq!(
            std::fs::read(&path).unwrap(),
            good,
            "a good read changes nothing"
        );

        let blob_bytes = std::fs::read(&blob).unwrap();
        let mut bad_magic = good.clone();
        bad_magic[0..MAGIC.len()].copy_from_slice(&[0xFFu8; MAGIC.len()]);
        let mut bad_version = good.clone();
        SCHEMA_VERSION
            .wrapping_add(1)
            .write_le(&mut bad_version[MAGIC.len()..HEADER_LEN]);
        let cases: [(&str, Vec<u8>); 4] = [
            ("wrong magic", bad_magic),
            ("other version", bad_version),
            ("shorter than the header", good[..4].to_vec()),
            ("empty", Vec::new()),
        ];
        for (name, bytes) in cases {
            std::fs::write(&path, &bytes).unwrap();
            let result = read(&path);
            assert!(
                matches!(
                    result,
                    Err(DurabilityError::InvalidMagic
                        | DurabilityError::SchemaVersionMismatch { .. })
                ),
                "{name}: expected a header error, got {:?}",
                result.map(|r| r.len())
            );
            assert_eq!(
                std::fs::read(&path).unwrap(),
                bytes,
                "{name}: file untouched"
            );
            assert_eq!(
                std::fs::read(&blob).unwrap(),
                blob_bytes,
                "{name}: blob untouched"
            );
        }

        std::fs::remove_file(&path).unwrap();
        assert!(
            matches!(read(&path), Err(DurabilityError::Io(_))),
            "no mmap file"
        );
        assert!(!path.exists(), "a missing file is not created");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A slot whose trailing marker byte isn't [`COMMITTED`] — exactly
    /// what the crash-safety diagnosis reproduced (a crash between a new
    /// slot's id write and its value write, or between the value and
    /// marker writes this round adds) — must be treated as if it had
    /// never been persisted at all, not read as whatever stale/garbage
    /// bytes happen to sit there. The corrupted value is deliberately set
    /// to something `sample()` never produces, so a passing assertion
    /// here can only mean the marker check actually excluded the slot,
    /// not a coincidence of matching bytes.
    #[test]
    fn a_slot_with_an_unset_commit_marker_is_treated_as_never_persisted() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_torn_slot").unwrap();
        let path = dir.join("amount.mmap");
        {
            let store = GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
            Flush::flush(&store).unwrap();
        }

        let corrupted_position = 1; // sample()[1] is id 2, amount_cents 4_200
        {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .unwrap();
            // SAFETY: same single-process exclusive-access assumption as
            // every other mapping in this module — a test-only corruption
            // of a file this same test just wrote and owns.
            let mut mmap = unsafe { MmapMut::map_mut(&file).unwrap() };
            let start = GenericMmapStore::<Order, Status, Amount>::slot_offset(corrupted_position);
            let id_width = uuid::Uuid::BYTE_WIDTH;
            let value_width = i64::BYTE_WIDTH;
            // Id bytes stay untouched — a real torn write always keeps a
            // valid-looking id. Value is corrupted to a sentinel
            // `sample()` never writes; marker is cleared.
            (-1i64).write_le(&mut mmap[start + id_width..start + id_width + value_width]);
            mmap[start + id_width + value_width] = 0;
            mmap.flush().unwrap();
        }

        let reopened = GenericMmapStore::<Order, Status, Amount>::open(sample(), &path).unwrap();
        assert_eq!(
            GetById::get(&reopened, uuid::Uuid::from_u128(2))
                .unwrap()
                .amount_cents,
            4_200,
            "an uncommitted slot must be re-seeded from the supplied record, not read as the \
             corrupted stale value"
        );
        assert_eq!(
            GetById::get(&reopened, uuid::Uuid::from_u128(1))
                .unwrap()
                .amount_cents,
            2_500,
            "an untouched slot must be unaffected by a neighboring slot's corruption"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- companion record blob / portability (STORAGE-015) ----

    #[test]
    fn create_writes_the_companion_blob_and_open_portable_round_trips_every_field() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_portable").unwrap();
        let path = dir.join("amount.mmap");
        {
            let mut store =
                GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
            UpdateField::update(&mut store, uuid::Uuid::from_u128(1), 77_000).unwrap();
            Flush::flush(&store).unwrap();
        }
        assert!(
            blob_path(&path).is_file(),
            "create must write <path>.records"
        );

        // Records come back in creation order, every field intact.
        let records =
            GenericMmapStore::<Order, Status, Amount>::read_portable_records(&path).unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].id, uuid::Uuid::from_u128(1));
        assert_eq!(records[1].id, uuid::Uuid::from_u128(2));
        assert_eq!(records[1].status, OrderStatus::Pending);
        assert_eq!(records[1].created_at_unix_ms, 2_000);

        let reopened = GenericMmapStore::<Order, Status, Amount>::open_portable(&path).unwrap();
        let first = GetById::get(&reopened, uuid::Uuid::from_u128(1)).unwrap();
        // The mmap-backed field reads from the mmap file (the update
        // survived), the non-durable fields from the blob.
        assert_eq!(first.amount_cents, 77_000);
        assert_eq!(first.status, OrderStatus::Shipped);
        assert_eq!(first.customer_id, uuid::Uuid::from_u128(100));
        assert_eq!(first.created_at_unix_ms, 1_000);
        assert_eq!(
            FilterEq::filter_eq(&reopened, &OrderStatus::Pending),
            vec![uuid::Uuid::from_u128(2)]
        );
        let mut scanned = ScanField::scan(&reopened);
        scanned.sort_unstable();
        assert_eq!(scanned, vec![4_200, 77_000]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copying_both_files_to_a_fresh_directory_reopens_portably() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_portable_copy").unwrap();
        let path = dir.join("amount.mmap");
        {
            let mut store =
                GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
            UpdateField::update(&mut store, uuid::Uuid::from_u128(2), 1).unwrap();
            Flush::flush(&store).unwrap();
        }

        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let copied = elsewhere.join("renamed.mmap");
        std::fs::copy(&path, &copied).unwrap();
        std::fs::copy(blob_path(&path), blob_path(&copied)).unwrap();

        let reopened = GenericMmapStore::<Order, Status, Amount>::open_portable(&copied).unwrap();
        assert_eq!(
            GetById::get(&reopened, uuid::Uuid::from_u128(2))
                .unwrap()
                .amount_cents,
            1
        );
        assert_eq!(
            GetById::get(&reopened, uuid::Uuid::from_u128(1))
                .unwrap()
                .status,
            OrderStatus::Shipped
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_companion_is_unreadable_naming_its_path_and_plain_open_heals_it() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_portable_missing").unwrap();
        let path = dir.join("amount.mmap");
        GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
        let companion = blob_path(&path);
        std::fs::remove_file(&companion).unwrap();

        // Both portable entry points fail distinctly, without touching the
        // mmap file, and without a panic.
        match GenericMmapStore::<Order, Status, Amount>::read_portable_records(&path) {
            Err(DurabilityError::RecordBlobUnreadable { path: p, .. }) => assert_eq!(p, companion),
            other => panic!("expected RecordBlobUnreadable, got {other:?}"),
        }
        assert!(matches!(
            GenericMmapStore::<Order, Status, Amount>::open_portable(&path),
            Err(DurabilityError::RecordBlobUnreadable { .. })
        ));
        assert!(!companion.exists(), "a failed read must not create a blob");

        // The caller-supplied path (the pre-feature contract) heals it.
        GenericMmapStore::<Order, Status, Amount>::open(sample(), &path).unwrap();
        assert!(companion.is_file());
        let healed = GenericMmapStore::<Order, Status, Amount>::open_portable(&path).unwrap();
        assert_eq!(
            GetById::get(&healed, uuid::Uuid::from_u128(1))
                .unwrap()
                .amount_cents,
            2_500
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_rewrites_the_companion_only_when_the_record_set_changed() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_portable_stale").unwrap();
        let path = dir.join("amount.mmap");
        GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
        let companion = blob_path(&path);
        let before = std::fs::read(&companion).unwrap();
        let mtime_before = std::fs::metadata(&companion).unwrap().modified().unwrap();

        // Same dataset: no write at all — bytes and mtime unchanged.
        GenericMmapStore::<Order, Status, Amount>::open(sample(), &path).unwrap();
        GenericMmapStore::<Order, Status, Amount>::open_portable(&path).unwrap();
        assert_eq!(std::fs::read(&companion).unwrap(), before);
        assert_eq!(
            std::fs::metadata(&companion).unwrap().modified().unwrap(),
            mtime_before
        );

        // A changed non-durable field: rewritten, and the new value is what
        // `open_portable` sees afterwards.
        let mut changed = sample();
        changed[0].status = OrderStatus::Refunded;
        GenericMmapStore::<Order, Status, Amount>::open(changed, &path).unwrap();
        assert_ne!(std::fs::read(&companion).unwrap(), before);
        let reopened = GenericMmapStore::<Order, Status, Amount>::open_portable(&path).unwrap();
        assert_eq!(
            GetById::get(&reopened, uuid::Uuid::from_u128(1))
                .unwrap()
                .status,
            OrderStatus::Refunded
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_production_store_blob_at_the_companion_path_is_a_magic_error() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_portable_dog_blob").unwrap();
        let path = dir.join("amount.mmap");
        GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
        let companion = blob_path(&path);
        crate::test_support::foreign_dog_blob()
            .write(&companion)
            .unwrap();

        match GenericMmapStore::<Order, Status, Amount>::read_portable_records(&path) {
            Err(DurabilityError::RecordBlobUnreadable { cause, .. }) => {
                assert!(cause.starts_with("magic number mismatch"), "{cause}");
            }
            other => panic!("expected RecordBlobUnreadable, got {other:?}"),
        }
        // A foreign file counts as stale: plain `open` replaces it.
        GenericMmapStore::<Order, Status, Amount>::open(sample(), &path).unwrap();
        GenericMmapStore::<Order, Status, Amount>::open_portable(&path).unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stray_temp_file_is_not_a_companion_and_the_mmap_file_alone_is_not_portable() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_portable_mmap_only").unwrap();
        let path = dir.join("amount.mmap");
        GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
        let companion = blob_path(&path);
        std::fs::remove_file(&companion).unwrap();
        // The mmap file is still a perfectly good mmap file on its own...
        GenericMmapStore::<Order, Status, Amount>::open(sample(), &path).unwrap();
        // ...and now has a blob again; the mmap file's own header errors are
        // untouched by all of this (a truncated mmap file is still InvalidMagic).
        std::fs::write(&path, [0u8; 4]).unwrap();
        assert!(matches!(
            GenericMmapStore::<Order, Status, Amount>::open_portable(&path),
            Err(DurabilityError::InvalidMagic)
        ));
        assert!(matches!(
            GenericMmapStore::<Order, Status, Amount>::open(sample(), &path),
            Err(DurabilityError::InvalidMagic)
        ));
        // ...and the failed `open` did not touch the (still-current) blob.
        assert!(
            GenericMmapStore::<Order, Status, Amount>::read_portable_records(&path).is_ok(),
            "an mmap-file failure must leave a valid companion untouched"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn employees() -> Vec<Employee> {
        vec![Employee {
            id: uuid::Uuid::from_u128(7),
            name: "Ada".into(),
            department: Department::Engineering,
            salary_cents: 1_200_000,
            manager_id: None,
        }]
    }

    #[test]
    fn an_employee_blob_read_as_orders_is_a_tag_error_and_plain_open_heals_it() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_portable_other_tag").unwrap();
        let path = dir.join("store.mmap");
        // Both stores are `Uuid`-keyed with an `i64` scannable field, so
        // the mmap file itself is interchangeable; only the companion's
        // tag says whose records it holds.
        GenericMmapStore::<Employee, DepartmentField, SalaryCents>::create(employees(), &path)
            .unwrap();

        // Acceptance criterion 1: refused by name, before any decode.
        match GenericMmapStore::<Order, Status, Amount>::read_portable_records(&path) {
            Err(DurabilityError::RecordBlobUnreadable { path: p, cause }) => {
                assert_eq!(p, blob_path(&path));
                assert!(
                    cause.starts_with(
                        "schema tag mismatch: this store expects `order_customer::Order`"
                    ),
                    "{cause}"
                );
            }
            other => panic!("expected RecordBlobUnreadable, got {other:?}"),
        }
        assert!(matches!(
            GenericMmapStore::<Order, Status, Amount>::open_portable(&path),
            Err(DurabilityError::RecordBlobUnreadable { .. })
        ));
        // Criterion 5: the same file is current for the type that wrote it.
        assert!(GenericRecordBlob::new(&employees()).is_current_at(&blob_path(&path)));
        assert!(!GenericRecordBlob::new(&sample()).is_current_at(&blob_path(&path)));

        // Criterion 2: `open` with the caller's `Order`s treats the
        // wrong-tag blob as stale and rewrites it.
        let store = GenericMmapStore::<Order, Status, Amount>::open(sample(), &path).unwrap();
        assert_eq!(
            store.get(uuid::Uuid::from_u128(1)).map(|o| o.amount_cents),
            Some(2_500)
        );
        let reopened = GenericMmapStore::<Order, Status, Amount>::open_portable(&path).unwrap();
        assert_eq!(
            reopened
                .get(uuid::Uuid::from_u128(2))
                .map(|o| o.amount_cents),
            Some(4_200)
        );
        assert_eq!(
            GenericMmapStore::<Order, Status, Amount>::read_portable_records(&path).unwrap(),
            sample()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_version_1_companion_is_a_version_error_and_plain_open_heals_it() {
        let dir = crate::test_support::fresh_temp_dir("generic_mmap_portable_v1_blob").unwrap();
        let path = dir.join("amount.mmap");
        GenericMmapStore::<Order, Status, Amount>::create(sample(), &path).unwrap();
        let companion = blob_path(&path);
        // The exact image STORAGE-015 v0.1.0 wrote: version 1, the shared
        // 20-byte header, no tag before the body.
        let current = std::fs::read(&companion).unwrap();
        let mut v1 = current[..20].to_vec();
        v1.extend_from_slice(&current[28..]);
        v1[8..12].copy_from_slice(&1u32.to_le_bytes());
        std::fs::write(&companion, &v1).unwrap();

        // Criterion 3: version mismatch on the read-only path...
        match GenericMmapStore::<Order, Status, Amount>::read_portable_records(&path) {
            Err(DurabilityError::RecordBlobUnreadable { cause, .. }) => {
                assert!(
                    cause.starts_with("blob version mismatch: file has 1, this build expects 2"),
                    "{cause}"
                );
            }
            other => panic!("expected RecordBlobUnreadable, got {other:?}"),
        }
        // Criterion 5: ...and not current for `open`'s check...
        assert!(!GenericRecordBlob::new(&sample()).is_current_at(&companion));
        // ...so `open` rewrites it as a version-2 blob, byte-for-byte the
        // one `create` wrote.
        GenericMmapStore::<Order, Status, Amount>::open(sample(), &path).unwrap();
        assert_eq!(std::fs::read(&companion).unwrap(), current);
        GenericMmapStore::<Order, Status, Amount>::open_portable(&path).unwrap();

        let _ = std::fs::remove_dir_all(&dir);
    }
    type OrderCore = GenericMmapStore<Order, Status, Amount>;

    fn order(n: u128) -> Order {
        Order {
            id: uuid::Uuid::from_u128(n),
            customer_id: uuid::Uuid::from_u128(100),
            amount_cents: 1,
            status: OrderStatus::Pending,
            created_at_unix_ms: 1,
            discount_cents: 0,
        }
    }

    /// `INS-FR-004` (ADR-0046): a log entry with no slot — the state a
    /// crash between the log append and the slot append leaves — is
    /// reconciled by `open` exactly like any record with no slot: a slot
    /// is appended, the blob rewritten, the log removed.
    #[test]
    fn a_logged_record_with_no_slot_is_healed_by_open() {
        let dir = crate::test_support::fresh_temp_dir("mmap_insert_log_no_slot").unwrap();
        let path = dir.join("orders.mmap");
        let log = insert_log::log_path(&path);
        drop(OrderCore::create(sample(), &path).unwrap());
        insert_log::append(&log, &order(3)).unwrap();

        let reopened = OrderCore::open_portable(&path).unwrap();
        assert_eq!(reopened.get(uuid::Uuid::from_u128(3)), Some(order(3)));
        assert_eq!(reopened.all_ids().len(), 3);
        assert!(reopened.is_gapless(), "its slot was appended");
        assert!(!log.exists());
        assert_eq!(OrderCore::read_portable_records(&path).unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `INS-FR-004`: a fold that stopped after the blob rewrite and
    /// before the log was cleared leaves entries the blob already holds
    /// — replayed without duplicates, by id.
    #[test]
    fn a_log_entry_the_blob_already_holds_is_skipped() {
        let dir = crate::test_support::fresh_temp_dir("mmap_insert_log_dup").unwrap();
        let path = dir.join("orders.mmap");
        let log = insert_log::log_path(&path);
        drop(OrderCore::create(sample(), &path).unwrap());
        insert_log::append(&log, &order(2)).unwrap();
        insert_log::append(&log, &order(3)).unwrap();
        insert_log::append(&log, &order(3)).unwrap();

        let records = OrderCore::read_portable_records(&path).unwrap();
        let ids: Vec<u128> = records.iter().map(|o| o.id.as_u128()).collect();
        assert_eq!(ids, vec![1, 2, 3]);
        let reopened = OrderCore::open_portable(&path).unwrap();
        assert_eq!(reopened.all_ids().len(), 3);
        assert!(!log.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `INS-FR-004`: `create` starts with no log — a stale one at the
    /// path belongs to a store that no longer exists.
    #[test]
    fn create_removes_a_stale_insert_log() {
        let dir = crate::test_support::fresh_temp_dir("mmap_insert_log_stale").unwrap();
        let path = dir.join("orders.mmap");
        let log = insert_log::log_path(&path);
        insert_log::append(&log, &order(9)).unwrap();
        let store = OrderCore::create(sample(), &path).unwrap();
        assert!(!log.exists());
        assert_eq!(store.all_ids().len(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `INS-FR-002`: the same `open` that fails the header check never
    /// reaches the log, and a foreign log is refused by name before the
    /// mmap file is touched.
    #[test]
    fn a_foreign_insert_log_is_refused_by_name_from_open_and_read_portable() {
        let dir = crate::test_support::fresh_temp_dir("mmap_insert_log_foreign").unwrap();
        let path = dir.join("orders.mmap");
        drop(OrderCore::create(sample(), &path).unwrap());
        let employee = Employee {
            id: uuid::Uuid::from_u128(1),
            name: "x".into(),
            department: Department::Engineering,
            salary_cents: 1,
            manager_id: None,
        };
        insert_log::append(&insert_log::log_path(&path), &employee).unwrap();
        for result in [
            OrderCore::read_portable_records(&path).map(|_| ()),
            OrderCore::open(sample(), &path).map(|_| ()),
        ] {
            match result {
                Err(DurabilityError::RecordBlobUnreadable { path: p, cause }) => {
                    assert!(p.ends_with("orders.mmap.inserts"), "{p:?}");
                    assert!(cause.contains("schema tag mismatch"), "{cause}");
                }
                other => panic!("expected RecordBlobUnreadable, got {other:?}"),
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `REP-FR-002`/`REP-FR-003` (ADR-0049): a replace moves the id to
    /// its new index bucket, rewrites the slot in place (no new slot),
    /// swaps the record, and — through the log — survives a portable
    /// reopen, after which the log is gone and a second reopen writes
    /// nothing; an unknown id is refused with nothing written.
    /// `needs_compaction` is false for a freshly created store, true after
    /// a write (the log holds it) or a delete (the log and a retired
    /// slot), and false again once `compact` has folded both.
    #[test]
    fn needs_compaction_tracks_the_log_and_retired_slots() {
        let dir = crate::test_support::fresh_temp_dir("mmap_needs_compaction").unwrap();
        let path = dir.join("orders.mmap");
        let mut store = OrderCore::create(sample(), &path).unwrap();
        assert!(!store.needs_compaction(), "nothing written since create");

        let mut replaced = order(2);
        replaced.amount_cents = 1;
        store.replace(replaced).unwrap();
        assert!(store.needs_compaction(), "a replace is logged");
        store.compact().unwrap();
        assert!(!store.needs_compaction(), "compact folded the log");

        store.delete(uuid::Uuid::from_u128(1)).unwrap();
        assert!(store.needs_compaction(), "a delete is logged");
        store.compact().unwrap();
        assert!(!store.needs_compaction(), "and its slot reclaimed");
    }

    #[test]
    fn replace_moves_the_index_rewrites_the_slot_and_survives_reopen() {
        let dir = crate::test_support::fresh_temp_dir("mmap_replace").unwrap();
        let path = dir.join("orders.mmap");
        let log = insert_log::log_path(&path);
        {
            let mut store = OrderCore::create(sample(), &path).unwrap();
            let slots_before = store.all_ids().len();
            let mut replaced = order(2);
            replaced.amount_cents = 9_999;
            replaced.status = OrderStatus::Shipped;
            replaced.discount_cents = 5;
            store.replace(replaced.clone()).unwrap();
            assert!(log.exists(), "the new version is logged");
            assert_eq!(store.get(replaced.id), Some(replaced.clone()));
            assert_eq!(store.all_ids().len(), slots_before, "no new slot");
            let mut shipped = store.filter_eq(&OrderStatus::Shipped);
            shipped.sort();
            assert_eq!(
                shipped,
                vec![uuid::Uuid::from_u128(1), uuid::Uuid::from_u128(2)]
            );
            assert!(store.filter_eq(&OrderStatus::Pending).is_empty());
            let mut amounts = store.scan();
            amounts.sort_unstable();
            assert_eq!(amounts, vec![2_500, 9_999]);

            match store.replace(order(42)) {
                Err(ReplaceError::NotFound(id)) => assert_eq!(id, uuid::Uuid::from_u128(42)),
                other => panic!("expected NotFound, got {other:?}"),
            }
            assert_eq!(store.all_ids().len(), 2);
        }
        let reopened = OrderCore::open_portable(&path).unwrap();
        let got = reopened.get(uuid::Uuid::from_u128(2)).unwrap();
        assert_eq!(got.discount_cents, 5, "a non-scannable field replaced");
        assert_eq!(
            got.status,
            OrderStatus::Shipped,
            "the indexed field replaced"
        );
        assert_eq!(got.amount_cents, 9_999, "the slot rewritten");
        assert_eq!(
            reopened.filter_eq(&OrderStatus::Shipped).len(),
            2,
            "the index rebuilt from the folded blob"
        );
        assert!(!log.exists(), "folded");
        let blob_before = std::fs::read(blob_path(&path)).unwrap();
        drop(reopened);
        drop(OrderCore::open_portable(&path).unwrap());
        assert_eq!(
            std::fs::read(blob_path(&path)).unwrap(),
            blob_before,
            "a second reopen writes nothing"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `REP-FR-003`: the fold applies a logged record over the blob's
    /// copy by id — the log is the later fact — and a replay of an entry
    /// the blob already carries is a no-op, so an interrupted fold stays
    /// idempotent; log order decides between two versions of one id.
    #[test]
    fn a_logged_replacement_wins_over_the_blob_in_the_fold() {
        let dir = crate::test_support::fresh_temp_dir("mmap_replace_fold").unwrap();
        let path = dir.join("orders.mmap");
        let log = insert_log::log_path(&path);
        drop(OrderCore::create(sample(), &path).unwrap());
        let mut v1 = order(1);
        v1.discount_cents = 1;
        let mut v2 = order(1);
        v2.discount_cents = 2;
        insert_log::append(&log, &v1).unwrap();
        insert_log::append(&log, &order(3)).unwrap();
        insert_log::append(&log, &v2).unwrap();

        let records = OrderCore::read_portable_records(&path).unwrap();
        let ids: Vec<u128> = records.iter().map(|o| o.id.as_u128()).collect();
        assert_eq!(ids, vec![1, 2, 3], "position kept, newcomer appended");
        assert_eq!(records[0].discount_cents, 2, "the later entry wins");
        let reopened = OrderCore::open_portable(&path).unwrap();
        assert_eq!(
            reopened
                .get(uuid::Uuid::from_u128(1))
                .unwrap()
                .discount_cents,
            2
        );
        assert!(!log.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `DEL-FR-002`/`DEL-FR-004` (ADR-0051): a delete removes the record
    /// from every read, retires its slot (the fast scan path stands down,
    /// the fallback reads only live slots), refuses a repeat, survives a
    /// portable reopen with the log folded and gone, and the id can be
    /// inserted again afterwards — the later log entry winning.
    #[test]
    fn delete_retires_the_slot_survives_reopen_and_allows_reinsert() {
        let dir = crate::test_support::fresh_temp_dir("mmap_delete").unwrap();
        let path = dir.join("orders.mmap");
        let log = insert_log::log_path(&path);
        let two = uuid::Uuid::from_u128(2);
        {
            let mut store = OrderCore::create(sample(), &path).unwrap();
            assert!(store.is_gapless());
            store.delete(two).unwrap();
            assert!(log.exists(), "the tombstone is logged");
            assert!(store.get(two).is_none());
            assert_eq!(store.all_ids(), vec![uuid::Uuid::from_u128(1)]);
            assert!(store.filter_eq(&OrderStatus::Pending).is_empty());
            assert!(!store.is_gapless(), "the retired slot is a gap");
            assert_eq!(store.scan(), vec![2_500], "only the live slot is read");
            match store.delete(two) {
                Err(DeleteError::NotFound(id)) => assert_eq!(id, two),
                other => panic!("expected NotFound, got {other:?}"),
            }
        }
        let reopened = OrderCore::open_portable(&path).unwrap();
        assert!(reopened.get(two).is_none());
        assert_eq!(reopened.all_ids().len(), 1);
        assert!(!log.exists(), "folded");
        assert_eq!(
            OrderCore::read_portable_records(&path)
                .unwrap()
                .iter()
                .map(|o| o.id)
                .collect::<Vec<_>>(),
            vec![uuid::Uuid::from_u128(1)]
        );
        drop(reopened);
        {
            let mut store = OrderCore::open_portable(&path).unwrap();
            let mut again = order(2);
            again.amount_cents = 77;
            store.insert(again.clone()).unwrap();
            assert_eq!(store.get(two), Some(again));
            let mut amounts = store.scan();
            amounts.sort_unstable();
            assert_eq!(amounts, vec![77, 2_500]);
        }
        let reopened = OrderCore::open_portable(&path).unwrap();
        assert_eq!(
            reopened.get(two).unwrap().amount_cents,
            77,
            "the re-insert survives"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `DEL-FR-004`: the fold applies a tombstone over the blob's copy
    /// and a later item over the tombstone, in log order; a tombstone
    /// for an id nothing holds is a no-op.
    #[test]
    fn the_fold_applies_tombstones_in_log_order() {
        let dir = crate::test_support::fresh_temp_dir("mmap_delete_fold").unwrap();
        let path = dir.join("orders.mmap");
        let log = insert_log::log_path(&path);
        drop(OrderCore::create(sample(), &path).unwrap());
        let tag = <Order as SchemaTag>::SCHEMA_TAG;
        insert_log::append_tombstone(&log, tag, &uuid::Uuid::from_u128(1)).unwrap();
        insert_log::append_tombstone(&log, tag, &uuid::Uuid::from_u128(99)).unwrap();
        insert_log::append(&log, &order(3)).unwrap();
        insert_log::append_tombstone(&log, tag, &uuid::Uuid::from_u128(3)).unwrap();
        insert_log::append(&log, &order(3)).unwrap();
        let ids: Vec<u128> = OrderCore::read_portable_records(&path)
            .unwrap()
            .iter()
            .map(|o| o.id.as_u128())
            .collect();
        assert_eq!(ids, vec![2, 3]);
        let reopened = OrderCore::open_portable(&path).unwrap();
        assert_eq!(reopened.all_ids().len(), 2);
        assert!(reopened.get(uuid::Uuid::from_u128(1)).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `CMP-FR-002` (ADR-0052): after an insert, an update, a replace,
    /// and a delete, `compact` reports the live count, the one retired
    /// slot, and every log entry; the log is gone, the fast scan path is
    /// back, every read is unchanged, a portable reopen serves the same
    /// data without writing, and a second compaction reclaims nothing.
    /// A failed sync of deferred entries at the start of `compact` leaves
    /// the slot layout and every read as they were.
    #[cfg(feature = "test-support")]
    #[test]
    fn a_failed_deferred_sync_in_compact_changes_nothing() {
        use crate::test_support::{arm_fault, Fault};
        let dir = crate::test_support::fresh_temp_dir("mmap_compact_sync_fail").unwrap();
        let path = dir.join("orders.mmap");
        let mut store = OrderCore::create(sample(), &path).unwrap();
        store.defer_sync();
        store.insert(order(3)).unwrap();
        store.delete(uuid::Uuid::from_u128(1)).unwrap();
        assert!(!store.is_gapless());
        let before_get: Vec<Option<Order>> = (1..=3)
            .map(|n| store.get(uuid::Uuid::from_u128(n)))
            .collect();
        let mut before_scan = store.scan();
        before_scan.sort_unstable();
        arm_fault(Fault::GroupSync);
        assert!(store.compact().is_err());
        assert!(!store.is_gapless(), "the slot file was not rewritten");
        let after_get: Vec<Option<Order>> = (1..=3)
            .map(|n| store.get(uuid::Uuid::from_u128(n)))
            .collect();
        assert_eq!(after_get, before_get);
        let mut after_scan = store.scan();
        after_scan.sort_unstable();
        assert_eq!(after_scan, before_scan);
    }

    #[test]
    fn compact_reclaims_retired_slots_folds_the_log_and_changes_no_read() {
        let dir = crate::test_support::fresh_temp_dir("mmap_compact").unwrap();
        let path = dir.join("orders.mmap");
        let log = insert_log::log_path(&path);
        let mut store = OrderCore::create(sample(), &path).unwrap();
        store.insert(order(3)).unwrap();
        store.update(uuid::Uuid::from_u128(1), 111).unwrap();
        let mut replaced = order(3);
        replaced.discount_cents = 9;
        store.replace(replaced).unwrap();
        store.delete(uuid::Uuid::from_u128(2)).unwrap();
        assert!(!store.is_gapless());
        let before_get: Vec<Option<Order>> = (1..=3)
            .map(|n| store.get(uuid::Uuid::from_u128(n)))
            .collect();
        let mut before_scan = store.scan();
        before_scan.sort_unstable();

        let report = store.compact().unwrap();
        assert_eq!(report.records, 2);
        assert_eq!(report.slots_reclaimed, 1);
        assert_eq!(report.log_entries_folded, 3, "insert, replace, tombstone");
        assert_eq!(report.edge_logs_folded, 0);
        assert!(!log.exists());
        assert!(store.is_gapless(), "the fast scan path is back");
        let after_get: Vec<Option<Order>> = (1..=3)
            .map(|n| store.get(uuid::Uuid::from_u128(n)))
            .collect();
        assert_eq!(after_get, before_get);
        let mut after_scan = store.scan();
        after_scan.sort_unstable();
        assert_eq!(after_scan, before_scan);
        assert_eq!(after_scan, vec![1, 111]);
        assert_eq!(
            store.compact().unwrap(),
            CompactionReport {
                records: 2,
                ..CompactionReport::default()
            }
        );

        // Writes after a compaction land as before.
        store.update(uuid::Uuid::from_u128(3), 5).unwrap();
        store.insert(order(4)).unwrap();
        drop(store);
        let reopened = OrderCore::open_portable(&path).unwrap();
        assert_eq!(
            reopened.get(uuid::Uuid::from_u128(1)).unwrap().amount_cents,
            111
        );
        assert_eq!(
            reopened.get(uuid::Uuid::from_u128(3)).unwrap().amount_cents,
            5
        );
        assert_eq!(
            reopened
                .get(uuid::Uuid::from_u128(3))
                .unwrap()
                .discount_cents,
            9
        );
        assert!(reopened.get(uuid::Uuid::from_u128(2)).is_none());
        assert_eq!(reopened.all_ids().len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
