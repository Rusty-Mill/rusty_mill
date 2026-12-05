//! The segment-backed record store, opt-in (paged-records design §7.1,
//! §7.2, ADR-0139): record bodies on disk in log-structured segments, an
//! in-RAM key directory, the slot files unchanged.
//!
//! A segment store is handed out only as [`SegmentStore`], a newtype over
//! [`GenericMmapStore`] whose bodies are segments. It implements every
//! store trait the plain type does except the infallible
//! [`GetById`](super::query::GetById), so every read through it, or
//! through any layer stacked on it, goes through
//! [`TryGetById`](super::query::TryGetById) and can only fail as `Err`:
//!
//! ```compile_fail
//! # use rusty_multimodal_db_engine::generic::query::GetById;
//! # use rusty_multimodal_db_engine::generic::segment_store::SegmentStore;
//! # use rusty_multimodal_db_engine::generic::traits::{IndexedField, Record, ScannableField};
//! # #[derive(Clone, serde::Serialize, serde::Deserialize)]
//! # struct Row { id: u32, kind: u8, n: i64 }
//! # impl Record for Row { type Id = u32; fn id(&self) -> u32 { self.id } }
//! # struct Kind;
//! # impl IndexedField<Kind> for Row { type IndexValue = u8; fn indexed_value(&self) -> &u8 { &self.kind } }
//! # struct N;
//! # impl ScannableField<N> for Row {
//! #     type ScanValue = i64;
//! #     fn scannable_value(&self) -> i64 { self.n }
//! #     fn set_scannable_value(&mut self, v: i64) { self.n = v }
//! # }
//! fn read(store: &SegmentStore<Row, Kind, N>) -> Option<Row> {
//!     store.get(1) // error: a SegmentStore has no infallible `get`
//! }
//! ```
//!
//! The same read through the fallible path compiles:
//!
//! ```
//! # use rusty_multimodal_db_engine::durability::DurabilityError;
//! # use rusty_multimodal_db_engine::generic::query::TryGetById;
//! # use rusty_multimodal_db_engine::generic::segment_store::SegmentStore;
//! # use rusty_multimodal_db_engine::generic::traits::{IndexedField, Record, ScannableField};
//! # #[derive(Clone, serde::Serialize, serde::Deserialize)]
//! # struct Row { id: u32, kind: u8, n: i64 }
//! # impl Record for Row { type Id = u32; fn id(&self) -> u32 { self.id } }
//! # struct Kind;
//! # impl IndexedField<Kind> for Row { type IndexValue = u8; fn indexed_value(&self) -> &u8 { &self.kind } }
//! # struct N;
//! # impl ScannableField<N> for Row {
//! #     type ScanValue = i64;
//! #     fn scannable_value(&self) -> i64 { self.n }
//! #     fn set_scannable_value(&mut self, v: i64) { self.n = v }
//! # }
//! fn read(store: &SegmentStore<Row, Kind, N>) -> Result<Option<Row>, DurabilityError> {
//!     store.try_get(1)
//! }
//! ```
//!
//! The store owns `<path>.lock` for its whole life: a second
//! [`SegmentStore::open_segments`] of the same path, in this process or
//! another, returns [`DurabilityError::Locked`].

use super::mmap_field::MmapFieldValue;
use super::mmap_store::GenericMmapStore;
use super::query::{
    AllIds, Compact, Delete, FilterEq, ForEachRecord, Insert, Replace, ScanField, TryGetById,
    UpdateField,
};
use super::segment_log::heap::{acquire_lock, HeapStats};
use super::segment_log::{DEFAULT_SEGMENT_BYTES, MAX_SEGMENT_BYTES, MIN_SEGMENT_BYTES};
use super::store::{Flush, GroupCommit};
use super::traits::{IndexedField, ScannableField, SchemaTag};
use super::{CompactionReport, DeleteError, InsertError, NotFound, ReplaceError};
use crate::durability::DurabilityError;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::path::Path;

/// How a segment store cuts segments (design §7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeapOptions {
    /// Seal the active segment at this size. Default 64 MiB. Valid range
    /// 64 KiB ..= 2 GiB; not persisted, so it may change between opens.
    pub segment_bytes: u32,
}

impl Default for HeapOptions {
    fn default() -> Self {
        Self {
            segment_bytes: DEFAULT_SEGMENT_BYTES,
        }
    }
}

impl HeapOptions {
    /// `Err(InvalidOptions)` for an out-of-range `segment_bytes`.
    ///
    /// # Errors
    ///
    /// [`DurabilityError::InvalidOptions`].
    pub fn validate(&self) -> Result<(), DurabilityError> {
        if (MIN_SEGMENT_BYTES..=MAX_SEGMENT_BYTES).contains(&self.segment_bytes) {
            return Ok(());
        }
        Err(DurabilityError::InvalidOptions(format!(
            "segment_bytes {} is outside {MIN_SEGMENT_BYTES}..={MAX_SEGMENT_BYTES}",
            self.segment_bytes
        )))
    }
}

/// The segment heap's numbers, for the server's metrics (design §8.5).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct SegmentStats {
    pub segments: u64,
    pub bytes: u64,
    pub dead_bytes: u64,
    pub tombstone_bytes: u64,
    pub needs_compaction: bool,
    pub poisoned: bool,
    pub read_errors: u64,
    pub hints_rejected: u64,
    /// Bytes the last open cut from the active segment's torn tail: writes
    /// that were never acknowledged (design §8.3).
    pub tail_bytes_dropped: u64,
}

impl From<HeapStats> for SegmentStats {
    fn from(stats: HeapStats) -> Self {
        Self {
            segments: stats.segments,
            bytes: stats.bytes,
            dead_bytes: stats.dead_bytes,
            tombstone_bytes: stats.tombstone_bytes,
            needs_compaction: stats.needs_compaction,
            poisoned: stats.poisoned,
            read_errors: stats.read_errors,
            hints_rejected: stats.hints_rejected,
            tail_bytes_dropped: stats.tail_bytes_dropped,
        }
    }
}

/// A [`GenericMmapStore`] whose record bodies live in segments. See the
/// module docs.
pub struct SegmentStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker> + ScannableField<ScanMarker>,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    inner: GenericMmapStore<R, IndexMarker, ScanMarker>,
    /// The options it was opened with, which [`Self::reopen`] reuses.
    opts: HeapOptions,
}

impl<R, IndexMarker, ScanMarker> SegmentStore<R, IndexMarker, ScanMarker>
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
    /// Create a new, empty segment store at `path` (design §7.2). Takes
    /// `<path>.lock` before touching any file and holds it until drop.
    ///
    /// # Errors
    ///
    /// [`DurabilityError::InvalidOptions`], [`DurabilityError::Locked`],
    /// or [`DurabilityError::Io`] when a store already exists at `path`
    /// or a file cannot be created.
    pub fn create_segments(path: &Path, opts: HeapOptions) -> Result<Self, DurabilityError> {
        opts.validate()?;
        let lock = acquire_lock(path)?;
        Self::create_locked(path, lock, opts)
    }

    /// [`Self::create_segments`] under a lock the caller already holds,
    /// which the store takes ownership of instead of acquiring a second
    /// one: `migrate_to_segments` takes `<dst>.lock` first and keeps it
    /// throughout (design §11 step 3). `lock` must be `<path>.lock`.
    ///
    /// # Errors
    ///
    /// As [`Self::create_segments`], less [`DurabilityError::Locked`].
    pub(crate) fn create_locked(
        path: &Path,
        lock: crate::dir_lock::DirLock,
        opts: HeapOptions,
    ) -> Result<Self, DurabilityError> {
        opts.validate()?;
        Ok(Self {
            inner: GenericMmapStore::create_segments_locked(path, opts.segment_bytes, lock)?,
            opts,
        })
    }

    /// Open the segment store at `path` (design §7.7). Takes `<path>.lock`
    /// first and holds it until drop.
    ///
    /// # Errors
    ///
    /// [`DurabilityError::InvalidOptions`], [`DurabilityError::Locked`],
    /// [`DurabilityError::NeedsMigration`] for a map-layout store,
    /// [`DurabilityError::ForeignSegment`], [`DurabilityError::Corrupt`]
    /// for a bad entry in a sealed segment, or [`DurabilityError::Io`].
    pub fn open_segments(path: &Path, opts: HeapOptions) -> Result<Self, DurabilityError> {
        opts.validate()?;
        let lock = acquire_lock(path)?;
        Ok(Self {
            inner: GenericMmapStore::open_segments_locked(path, opts.segment_bytes, lock)?,
            opts,
        })
    }

    /// Close the files cleanly and re-run open (§7.7) while keeping the
    /// same `<path>.lock`, so no other opener gets in between: the verify
    /// step of migration (design §11 step 5) reads what a later open
    /// would.
    ///
    /// # Errors
    ///
    /// As [`Self::close`] and [`Self::open_segments`], less
    /// [`DurabilityError::Locked`]. The lock is released on an error.
    pub(crate) fn reopen(self) -> Result<Self, DurabilityError> {
        let path = self.inner.slot_path().to_path_buf();
        let opts = self.opts;
        let lock = self.inner.close_keeping_lock()?;
        Ok(Self {
            inner: GenericMmapStore::open_segments_locked(&path, opts.segment_bytes, lock)?,
            opts,
        })
    }

    /// Clean close (design §8.2): sync, flush the slots, and write the
    /// active segment's hint, so the next open need not scan it.
    ///
    /// # Errors
    ///
    /// A sync or flush failure.
    pub fn close(self) -> Result<(), DurabilityError> {
        self.inner.close()
    }

    /// Whether [`Compact::compact`] would reclaim anything (design §7.8).
    pub fn needs_compaction(&self) -> bool {
        self.inner.needs_compaction()
    }

    /// The heap's numbers for metrics (design §8.5).
    pub fn stats(&self) -> SegmentStats {
        self.inner
            .heap_stats()
            .map(SegmentStats::from)
            .unwrap_or_default()
    }

    /// Whether a failed truncate, sync or read poisoned the store: it then
    /// refuses writes until reopened (design §8.1).
    pub fn is_poisoned(&self) -> bool {
        self.stats().poisoned
    }

    /// The segments compaction may pick from (tests check them against
    /// the files on disk).
    #[cfg(all(test, feature = "test-support"))]
    pub(crate) fn accounted_segments(&self) -> Vec<u32> {
        self.inner.accounted_segments()
    }

    /// Seal the active segment now (tests set up compaction with it).
    #[cfg(test)]
    pub(crate) fn seal_active_segment(&self) -> Result<(), DurabilityError> {
        self.inner.seal_active_segment()
    }
}

impl<R, IndexMarker, ScanMarker> TryGetById<R> for SegmentStore<R, IndexMarker, ScanMarker>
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
        self.inner.try_get(id)
    }
}

impl<R, IndexMarker, ScanMarker> ForEachRecord<R> for SegmentStore<R, IndexMarker, ScanMarker>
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
        self.inner.for_each_overlaid(f)
    }
}

impl<R, IndexMarker, ScanMarker> AllIds<R> for SegmentStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker> + ScannableField<ScanMarker>,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    fn all_ids(&self) -> Vec<R::Id> {
        self.inner.all_ids()
    }

    fn id_count(&self) -> usize {
        self.inner.id_count()
    }
}

impl<R, IndexMarker, ScanMarker> FilterEq<R, IndexMarker>
    for SegmentStore<R, IndexMarker, ScanMarker>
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
        self.inner.filter_eq(value)
    }
}

impl<R, IndexMarker, ScanMarker> ScanField<R, ScanMarker>
    for SegmentStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    fn scan(&self) -> Vec<R::ScanValue> {
        self.inner.scan()
    }
}

impl<R, IndexMarker, ScanMarker> UpdateField<R, ScanMarker>
    for SegmentStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    fn update(&mut self, id: R::Id, value: R::ScanValue) -> Result<(), NotFound<R::Id>> {
        self.inner.update(id, value)
    }
}

impl<R, IndexMarker, ScanMarker> Insert<R> for SegmentStore<R, IndexMarker, ScanMarker>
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
    fn insert(&mut self, record: R) -> Result<(), InsertError<R::Id>> {
        self.inner.insert(record)
    }
}

impl<R, IndexMarker, ScanMarker> Replace<R> for SegmentStore<R, IndexMarker, ScanMarker>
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
        self.inner.replace(record)
    }
}

impl<R, IndexMarker, ScanMarker> Delete<R> for SegmentStore<R, IndexMarker, ScanMarker>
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
        self.inner.delete(id)
    }
}

impl<R, IndexMarker, ScanMarker> Compact for SegmentStore<R, IndexMarker, ScanMarker>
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
        self.inner.compact()
    }
}

impl<R, IndexMarker, ScanMarker> Flush for SegmentStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker>
        + ScannableField<ScanMarker>
        + Clone
        + Serialize
        + DeserializeOwned,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    fn flush(&self) -> Result<(), DurabilityError> {
        self.inner.flush()
    }
}

impl<R, IndexMarker, ScanMarker> GroupCommit for SegmentStore<R, IndexMarker, ScanMarker>
where
    R: IndexedField<IndexMarker> + ScannableField<ScanMarker>,
    R::Id: MmapFieldValue,
    R::ScanValue: MmapFieldValue,
{
    fn defer_sync(&mut self) {
        self.inner.defer_sync();
    }

    fn commit(&mut self) -> Result<(), DurabilityError> {
        self.inner.commit()
    }
}

#[cfg(test)]
mod tests;
