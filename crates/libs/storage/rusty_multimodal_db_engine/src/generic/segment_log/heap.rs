//! `SegmentHeap`: record bodies in the segment log, found through an
//! in-RAM key directory (paged-records design §7.5, §7.7, §7.8).
//!
//! The heap stores payloads by id and knows nothing of records: the store
//! above it encodes and decodes. It owns the writer lock (`<path>.lock`),
//! the key directory, per-segment accounting and the compaction step.

use super::{EntryKind, Location, LogConfig, Opened, Row, SegmentLog, UUID_LEN};
use crate::dir_lock::{DirLock, DirLockError};
use crate::durability::DurabilityError;
use crate::generic::insert_log::LogSync;
use crate::generic::mmap_field::MmapFieldValue;
use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// A sealed segment is a compaction candidate once this share of it is
/// dead (§7.8).
const DEAD_SHARE_NUMERATOR: u64 = 1;
const DEAD_SHARE_DENOMINATOR: u64 = 2;
/// When tombstones exceed this share of the heap, the oldest segment is a
/// candidate whatever its dead share (§7.8, the tombstone budget).
const TOMBSTONE_BUDGET_PERCENT: u64 = 10;

/// Bytes in RAM per segment (§7.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SegmentBytes {
    /// Every entry's frame, header excluded.
    pub(crate) entries: u64,
    /// Frames of puts the key directory points at.
    pub(crate) live_puts: u64,
    /// Frames of tombstones.
    pub(crate) tombstones: u64,
}

impl SegmentBytes {
    fn dead(&self) -> u64 {
        self.entries
            .saturating_sub(self.live_puts)
            .saturating_sub(self.tombstones)
    }
}

/// What the heap reports for the server's metrics (§8.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeapStats {
    pub(crate) segments: u64,
    pub(crate) bytes: u64,
    pub(crate) dead_bytes: u64,
    pub(crate) tombstone_bytes: u64,
    pub(crate) needs_compaction: bool,
    pub(crate) poisoned: bool,
    pub(crate) read_errors: u64,
    pub(crate) hints_rejected: u64,
    pub(crate) tail_bytes_dropped: u64,
}

/// What one compaction step reclaimed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reclaimed {
    pub(crate) segments: usize,
    pub(crate) bytes: u64,
}

/// The heap. `Id` is the record id, stored in `W = Id::BYTE_WIDTH` bytes.
#[derive(Debug)]
pub(crate) struct SegmentHeap<Id> {
    log: SegmentLog,
    keydir: HashMap<Id, Location>,
    bytes: BTreeMap<u32, SegmentBytes>,
    read_errors: AtomicU64,
    hints_rejected: u64,
    /// Bytes the last open cut from the active segment's torn tail (§8.3).
    tail_bytes_dropped: u64,
    /// Held for the heap's whole life: the writer lock (§7.2).
    _lock: DirLock,
}

/// `<path>.lock`, the file the writer lock is taken through.
pub(crate) fn lock_name(path: &Path) -> String {
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("{file}.lock")
}

/// Take `<path>.lock` (§7.2), as [`DurabilityError::Locked`] when another
/// store holds it.
///
/// # Errors
///
/// [`DurabilityError::Locked`], or [`DurabilityError::Io`] when the lock
/// file cannot be made.
pub(crate) fn acquire_lock(path: &Path) -> Result<DirLock, DurabilityError> {
    let dir = parent_dir(path);
    DirLock::acquire(&dir, &lock_name(path)).map_err(|error| match error {
        DirLockError::Held(_) => DurabilityError::Locked {
            path: path.to_path_buf(),
        },
        DirLockError::Io(path, source) => DurabilityError::Io(std::io::Error::new(
            source.kind(),
            format!("could not lock {}: {source}", path.display()),
        )),
    })
}

fn parent_dir(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// A store UUID that is unique with overwhelming likelihood, without a
/// random-number dependency: two independently seeded SipHash keys from
/// the standard library, over the time and the process id.
fn new_store_uuid() -> [u8; UUID_LEN] {
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let seed = (now, std::process::id());
    let hi = RandomState::new().hash_one(seed);
    let lo = RandomState::new().hash_one((seed, hi));
    let mut uuid = [0u8; UUID_LEN];
    uuid[..8].copy_from_slice(&hi.to_le_bytes());
    uuid[8..].copy_from_slice(&lo.to_le_bytes());
    uuid
}

fn id_bytes<Id: MmapFieldValue>(id: &Id) -> Vec<u8> {
    let mut bytes = vec![0u8; Id::BYTE_WIDTH];
    id.write_le(&mut bytes);
    bytes
}

fn frame_bytes(id_width: usize, len: u32) -> u64 {
    super::format::frame_len(id_width, len)
}

impl<Id> SegmentHeap<Id>
where
    Id: MmapFieldValue + Eq + Hash,
{
    fn config(
        path: &Path,
        tag: &'static str,
        uuid: [u8; UUID_LEN],
        segment_bytes: u32,
    ) -> LogConfig {
        LogConfig {
            path: path.to_path_buf(),
            tag,
            store_uuid: uuid,
            id_width: Id::BYTE_WIDTH,
            segment_bytes,
        }
    }

    /// A new, empty heap at `path`, under the writer lock `lock`.
    ///
    /// # Errors
    ///
    /// As [`SegmentLog::create`], mapped onto [`DurabilityError`].
    pub(crate) fn create(
        path: &Path,
        tag: &'static str,
        segment_bytes: u32,
        lock: DirLock,
    ) -> Result<Self, DurabilityError> {
        let log = SegmentLog::create(Self::config(path, tag, new_store_uuid(), segment_bytes))?;
        let mut bytes = BTreeMap::new();
        bytes.insert(log.active_segment()?, SegmentBytes::default());
        Ok(Self {
            log,
            keydir: HashMap::new(),
            bytes,
            read_errors: AtomicU64::new(0),
            hints_rejected: 0,
            tail_bytes_dropped: 0,
            _lock: lock,
        })
    }

    /// Open the heap at `path` under `lock` and build the key directory
    /// (§7.7 steps 2–5).
    ///
    /// # Errors
    ///
    /// As [`SegmentLog::open`], mapped onto [`DurabilityError`].
    pub(crate) fn open(
        path: &Path,
        tag: &'static str,
        segment_bytes: u32,
        lock: DirLock,
    ) -> Result<Self, DurabilityError> {
        let uuid = super::read_store_uuid(path)?.unwrap_or_else(new_store_uuid);
        let Opened {
            log,
            segments,
            hints_rejected,
            tail_bytes_dropped,
        } = SegmentLog::open(Self::config(path, tag, uuid, segment_bytes))?;
        let width = Id::BYTE_WIDTH;
        let mut bytes: BTreeMap<u32, SegmentBytes> = BTreeMap::new();
        // §7.7 step 4: the highest seq wins; on equal seq the higher
        // segment does (segments arrive oldest first).
        let mut winner: HashMap<Id, (u64, u32, Row)> = HashMap::new();
        for segment in &segments {
            let accounting = bytes.entry(segment.segment).or_default();
            for row in &segment.rows {
                let frame = frame_bytes(width, row.len);
                accounting.entries += frame;
                if row.kind == EntryKind::Tombstone {
                    accounting.tombstones += frame;
                }
                let id = Id::read_le(&row.id);
                let wins = winner
                    .get(&id)
                    .is_none_or(|&(seq, number, _)| (row.seq, segment.segment) >= (seq, number));
                if wins {
                    winner.insert(id, (row.seq, segment.segment, row.clone()));
                }
            }
        }
        let mut keydir = HashMap::with_capacity(winner.len());
        for (id, (_, segment, row)) in winner {
            if row.kind != EntryKind::Put {
                continue;
            }
            if let Some(accounting) = bytes.get_mut(&segment) {
                accounting.live_puts += frame_bytes(width, row.len);
            }
            keydir.insert(
                id,
                Location {
                    segment,
                    offset: row.offset,
                    len: row.len,
                    seq: row.seq,
                },
            );
        }
        Ok(Self {
            log,
            keydir,
            bytes,
            read_errors: AtomicU64::new(0),
            hints_rejected,
            tail_bytes_dropped,
            _lock: lock,
        })
    }

    /// Whether `id` has a live record.
    pub(crate) fn contains(&self, id: &Id) -> bool {
        self.keydir.contains_key(id)
    }

    /// Whether no segment holds any entry, put or tombstone: nothing was
    /// ever written, or all of it was compacted away.
    pub(crate) fn has_no_entries(&self) -> bool {
        self.bytes.values().all(|b| b.entries == 0)
    }

    /// Live records.
    pub(crate) fn len(&self) -> usize {
        self.keydir.len()
    }

    /// Every live id, unspecified order.
    pub(crate) fn ids(&self) -> impl Iterator<Item = &Id> {
        self.keydir.keys()
    }

    /// Write `payload` as `id`'s live body (§7.5 put).
    ///
    /// # Errors
    ///
    /// As [`SegmentLog::append`].
    pub(crate) fn put(
        &mut self,
        id: Id,
        payload: &[u8],
        when: LogSync,
    ) -> Result<(), DurabilityError> {
        let at = self
            .log
            .append(EntryKind::Put, &id_bytes(&id), payload, when)?;
        self.record_put(id, at);
        Ok(())
    }

    /// Append a tombstone for `id` and drop it from the key directory
    /// (§7.5 remove).
    ///
    /// # Errors
    ///
    /// As [`SegmentLog::append`].
    pub(crate) fn remove(&mut self, id: Id, when: LogSync) -> Result<(), DurabilityError> {
        let at = self
            .log
            .append(EntryKind::Tombstone, &id_bytes(&id), &[], when)?;
        let frame = frame_bytes(Id::BYTE_WIDTH, 0);
        let accounting = self.bytes.entry(at.segment).or_default();
        accounting.entries += frame;
        accounting.tombstones += frame;
        if let Some(old) = self.keydir.remove(&id) {
            self.retire(&old);
        }
        Ok(())
    }

    fn record_put(&mut self, id: Id, at: Location) {
        let frame = frame_bytes(Id::BYTE_WIDTH, at.len);
        let accounting = self.bytes.entry(at.segment).or_default();
        accounting.entries += frame;
        accounting.live_puts += frame;
        if let Some(old) = self.keydir.insert(id, at) {
            self.retire(&old);
        }
    }

    /// `old` stopped being live: its frame is dead bytes now.
    fn retire(&mut self, old: &Location) {
        if let Some(accounting) = self.bytes.get_mut(&old.segment) {
            accounting.live_puts = accounting
                .live_puts
                .saturating_sub(frame_bytes(Id::BYTE_WIDTH, old.len));
        }
    }

    /// `id`'s live body, checked (§7.5, §8.4). A failed read counts as a
    /// read error and poisons the heap.
    ///
    /// # Errors
    ///
    /// [`DurabilityError::Corrupt`] on any mismatch or I/O failure.
    pub(crate) fn get(&self, id: &Id) -> Result<Option<Vec<u8>>, DurabilityError> {
        let Some(at) = self.keydir.get(id) else {
            return Ok(None);
        };
        self.log.read(at, &id_bytes(id)).map(Some).map_err(|error| {
            self.read_errors.fetch_add(1, Ordering::Relaxed);
            error.into()
        })
    }

    /// Every live body once, read segment by segment in file order (§7.7).
    ///
    /// # Errors
    ///
    /// A read error (counted, and poisoning), or whatever `f` returns.
    pub(crate) fn for_each(
        &self,
        f: &mut dyn FnMut(Id, Vec<u8>) -> Result<(), DurabilityError>,
    ) -> Result<(), DurabilityError> {
        let mut order: Vec<(Location, Vec<u8>)> = self
            .keydir
            .iter()
            .map(|(id, at)| (*at, id_bytes(id)))
            .collect();
        order.sort_unstable_by_key(|(at, _)| (at.segment, at.offset));
        self.log
            .read_each::<DurabilityError>(&order, &mut |id, payload| f(Id::read_le(id), payload))
            .inspect_err(|error| {
                if matches!(error, DurabilityError::Corrupt { .. }) {
                    self.read_errors.fetch_add(1, Ordering::Relaxed);
                }
            })
    }

    /// Make every deferred write durable (§8.2 group commit).
    ///
    /// # Errors
    ///
    /// As [`SegmentLog::sync`].
    pub(crate) fn sync(&self) -> Result<(), DurabilityError> {
        Ok(self.log.sync()?)
    }

    /// Whether a failed truncate, sync or read poisoned the heap.
    pub(crate) fn is_poisoned(&self) -> bool {
        self.log.is_poisoned()
    }

    /// Poison the heap because a write the caller pairs with a heap write
    /// failed after the heap write landed, so the caller's indexes no
    /// longer match the key directory. Every later write refuses until a
    /// reopen rebuilds both from disk (§8.4).
    pub(crate) fn poison(&self, cause: String) -> DurabilityError {
        self.log.poison(cause).into()
    }

    /// `Err(Poisoned)` once poisoned, before a write touches anything.
    ///
    /// # Errors
    ///
    /// [`DurabilityError::Poisoned`].
    pub(crate) fn refuse_if_poisoned(&self) -> Result<(), DurabilityError> {
        if self.is_poisoned() {
            return Err(DurabilityError::Poisoned {
                cause: "an earlier truncate, sync, read or slot write failed; reopen the store"
                    .to_owned(),
            });
        }
        Ok(())
    }

    /// Sealed segments compaction should take now, oldest first (§7.8).
    ///
    /// # Errors
    ///
    /// When the log's state cannot be read.
    pub(crate) fn candidates(&self) -> Result<Vec<u32>, DurabilityError> {
        let active = self.log.active_segment()?;
        let mut picked: Vec<u32> = self
            .bytes
            .iter()
            .filter(|(&number, _)| number != active)
            .filter(|(_, b)| {
                b.entries > 0
                    && b.dead() * DEAD_SHARE_DENOMINATOR >= b.entries * DEAD_SHARE_NUMERATOR
            })
            .map(|(&number, _)| number)
            .collect();
        let total: u64 = self.bytes.values().map(|b| b.entries).sum();
        let tombstones: u64 = self.bytes.values().map(|b| b.tombstones).sum();
        if total > 0 && tombstones * 100 > total * TOMBSTONE_BUDGET_PERCENT {
            if let Some(&oldest) = self.bytes.keys().find(|&&n| n != active) {
                if !picked.contains(&oldest) {
                    picked.push(oldest);
                }
            }
        }
        picked.sort_unstable();
        Ok(picked)
    }

    /// Whether [`Self::candidates`] would return anything.
    pub(crate) fn needs_compaction(&self) -> bool {
        self.candidates().is_ok_and(|picked| !picked.is_empty())
    }

    /// Compact sealed segment `number` (§7.8): copy each live put forward
    /// with its seq, copy each tombstone forward only while an older
    /// segment could still hold a put for its id, sync, then delete the
    /// segment (hint, directory sync, segment, directory sync).
    ///
    /// # Errors
    ///
    /// A read, write or sync failure; the segment is then left in place,
    /// and anything already copied is a harmless equal-seq duplicate that
    /// the next open resolves to the higher segment.
    pub(crate) fn compact_segment(&mut self, number: u32) -> Result<u64, DurabilityError> {
        self.refuse_if_poisoned()?;
        let rows = self.log.rows_of(number)?;
        let oldest = self.log.is_oldest(number)?;
        let mut moved: Vec<(Id, Location)> = Vec::new();
        for row in &rows {
            let id = Id::read_le(&row.id);
            match row.kind {
                EntryKind::Put => {
                    let live = self
                        .keydir
                        .get(&id)
                        .is_some_and(|at| at.segment == number && at.offset == row.offset);
                    if !live {
                        continue;
                    }
                    let from = Location {
                        segment: number,
                        offset: row.offset,
                        len: row.len,
                        seq: row.seq,
                    };
                    let payload = self.log.read(&from, &row.id)?;
                    let to = self.log.append_with_seq(
                        EntryKind::Put,
                        &row.id,
                        &payload,
                        row.seq,
                        LogSync::Deferred,
                    )?;
                    moved.push((id, to));
                }
                EntryKind::Tombstone => {
                    if oldest || self.keydir.contains_key(&id) {
                        continue;
                    }
                    let to = self.log.append_with_seq(
                        EntryKind::Tombstone,
                        &row.id,
                        &[],
                        row.seq,
                        LogSync::Deferred,
                    )?;
                    let frame = frame_bytes(Id::BYTE_WIDTH, 0);
                    let accounting = self.bytes.entry(to.segment).or_default();
                    accounting.entries += frame;
                    accounting.tombstones += frame;
                }
            }
        }
        self.log.sync()?;
        for (id, to) in moved {
            self.record_put(id, to);
        }
        let removed = self.log.remove_segment(number);
        // Once the file is unlinked, it is gone from the accounting too,
        // even when the directory sync that makes the unlink durable
        // failed: compaction must never pick it again. The log still
        // counts it until that sync succeeds (`SegmentLog::sync` retries
        // it), so tombstones stay conservative meanwhile (§7.8).
        let reclaimed = if removed.is_ok() || self.log.is_unlinked(number)? {
            self.bytes.remove(&number).map_or(0, |b| b.entries)
        } else {
            0
        };
        removed?;
        Ok(reclaimed)
    }

    /// Compact every candidate (§7.8).
    ///
    /// # Errors
    ///
    /// As [`Self::compact_segment`]; segments compacted before the failure
    /// stay compacted.
    pub(crate) fn compact(&mut self) -> Result<Reclaimed, DurabilityError> {
        let mut reclaimed = Reclaimed::default();
        for number in self.candidates()? {
            reclaimed.bytes += self.compact_segment(number)?;
            reclaimed.segments += 1;
        }
        Ok(reclaimed)
    }

    /// Numbers for the server's metrics (§8.5).
    pub(crate) fn stats(&self) -> HeapStats {
        let header = super::format::SEGMENT_HEADER_LEN as u64;
        HeapStats {
            segments: self.bytes.len() as u64,
            bytes: self.bytes.values().map(|b| b.entries + header).sum(),
            dead_bytes: self.bytes.values().map(SegmentBytes::dead).sum(),
            tombstone_bytes: self.bytes.values().map(|b| b.tombstones).sum(),
            needs_compaction: self.needs_compaction(),
            poisoned: self.is_poisoned(),
            read_errors: self.read_errors.load(Ordering::Relaxed),
            hints_rejected: self.hints_rejected,
            tail_bytes_dropped: self.tail_bytes_dropped,
        }
    }

    /// Clean close (§8.2): sync, then write the active segment's hint.
    ///
    /// # Errors
    ///
    /// As [`SegmentLog::close`].
    pub(crate) fn close(self) -> Result<(), DurabilityError> {
        Ok(self.log.close()?)
    }

    /// [`Self::close`], handing back the writer lock instead of releasing
    /// it, so the store can reopen with no unlocked window (design §11
    /// step 5). On an error the lock is released with the heap.
    ///
    /// # Errors
    ///
    /// As [`SegmentLog::close`].
    pub(crate) fn close_keeping_lock(self) -> Result<DirLock, DurabilityError> {
        let Self { log, _lock, .. } = self;
        log.close()?;
        Ok(_lock)
    }

    /// Where `id`'s live entry sits: its segment and the byte just past
    /// its payload. Tests corrupt a body through it.
    #[cfg(test)]
    pub(crate) fn entry_end(&self, id: &Id) -> Option<(u32, u64)> {
        let at = self.keydir.get(id)?;
        Some((
            at.segment,
            u64::from(at.offset) + frame_bytes(Id::BYTE_WIDTH, at.len),
        ))
    }

    /// Point `id`'s key-directory value at `other`'s live entry, or at
    /// `id`'s own entry with `seq` lowered by one: the two identity faults
    /// PAGED-T2 reads must catch.
    #[cfg(test)]
    pub(crate) fn misdirect(&mut self, id: &Id, other: Option<&Id>) {
        let target = match other {
            Some(other) => self.keydir.get(other).copied(),
            None => self.keydir.get(id).map(|at| Location {
                seq: at.seq.saturating_sub(1),
                ..*at
            }),
        };
        if let Some(target) = target {
            self.keydir.insert(*id, target);
        }
    }

    /// The segments the heap keeps byte accounting for, oldest first:
    /// what compaction may pick from.
    #[cfg(all(test, feature = "test-support"))]
    pub(crate) fn accounted_segments(&self) -> Vec<u32> {
        self.bytes.keys().copied().collect()
    }

    /// Seal the active segment now (tests set up compaction with it).
    #[cfg(test)]
    ///
    /// # Errors
    ///
    /// As [`SegmentLog::seal`].
    pub(crate) fn seal(&self) -> Result<(), DurabilityError> {
        Ok(self.log.seal()?)
    }
}
