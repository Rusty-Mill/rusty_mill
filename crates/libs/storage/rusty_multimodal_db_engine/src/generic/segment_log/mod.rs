//! The append-only segment log that paged record storage keeps record
//! bodies in (paged-records design §7.3–§7.5, §8.1–§8.3, ADR-0139).
//!
//! Phase 1 ships this module on its own: crate-private, used by no store
//! yet, and covered by its own tests (PAGED-T2 at this layer). Phase 3's
//! `SegmentHeap` builds the key directory, accounting, compaction policy
//! and the public `DurabilityError` mapping on top of it.
//!
//! # What the log does
//!
//! - **Files.** Segments are `<path>.seg-NNNNNN`, numbered from 1; each
//!   sealed segment may have a `<path>.hint-NNNNNN` beside it ([`hint`]).
//!   Formats are in [`format`].
//! - **Appends** are framed entries with a CRC. A failed write is
//!   truncated back to the last complete entry, so the next append starts
//!   on an entry boundary. A failed truncate, or any failed `sync_data`,
//!   *poisons* the log: the write's outcome is unknown, writes and syncs
//!   are refused until the store is reopened, and reads keep working. A
//!   sync is never retried on a fresh handle (#1355's writer rules, moved
//!   here from `insert_log`).
//! - **Sealing.** When the next entry would push the active segment past
//!   `segment_bytes`, the log syncs it, writes its hint, then creates the
//!   next segment. A sealed segment never takes another byte. An entry
//!   larger than `segment_bytes` gets a segment of its own.
//! - **Group commit.** A [`LogSync::Deferred`] append is durable at the
//!   next [`SegmentLog::sync`]. Sealing syncs the segment it seals, so a
//!   deferred batch that crosses a seal is durable once `sync` returns.
//! - **Open** applies the recovery rule (§8.3): a bad entry in a sealed
//!   segment is corruption; the active segment is truncated at its first
//!   bad entry; a highest segment whose header is a torn prefix is
//!   deleted and recreated. Trusted hints replace scans (§7.4).
//! - **Reads** are positional and check the CRC, the kind, the id and the
//!   expected `seq`, so a read never returns another record's body or an
//!   older version of the same record. A failed read poisons the log
//!   (§8.4).
//! - **Removing a segment** (compaction's last step, §7.8) deletes its
//!   hint, syncs the directory, deletes the segment and syncs the
//!   directory again. Until that last sync succeeds the segment still
//!   counts as present, so a caller never drops a tombstone that an
//!   undurably deleted segment could still need.

mod error;
mod format;
pub(crate) mod heap;
mod hint;

pub(crate) use error::SegmentError;
pub(crate) use format::{EntryKind, Row, SEGMENT_HEADER_LEN, UUID_LEN};

use crate::durability::sync_parent_dir;
use crate::generic::insert_log::LogSync;
use format::{
    encode_entry, encode_header, frame_crc, frame_header_len, frame_len, split_frame_header,
};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

/// The smallest `segment_bytes` a log accepts (§7.2).
pub(crate) const MIN_SEGMENT_BYTES: u32 = 64 * 1024;
/// The largest `segment_bytes` a log accepts (§7.2): 2 GiB, so every
/// entry offset in a segment fits the `u32` a row stores.
pub(crate) const MAX_SEGMENT_BYTES: u32 = 1 << 31;
/// The segment size a store uses unless told otherwise (§7.2).
pub(crate) const DEFAULT_SEGMENT_BYTES: u32 = 64 << 20;

/// What a log is: where its files live, whose they are, and how it cuts
/// segments. Everything here but `segment_bytes` must be the same on
/// every open; `segment_bytes` may change between opens (§7.2).
#[derive(Clone, Debug)]
pub(crate) struct LogConfig {
    /// The store path; segment and hint files are flat siblings of it.
    pub(crate) path: PathBuf,
    /// The record type's schema tag, hashed into every header.
    pub(crate) tag: &'static str,
    /// Fixed at create; a segment or hint with another UUID is foreign.
    pub(crate) store_uuid: [u8; UUID_LEN],
    /// Bytes of an id in every entry and row.
    pub(crate) id_width: usize,
    /// Seal the active segment before it would grow past this.
    pub(crate) segment_bytes: u32,
}

impl LogConfig {
    fn validate(&self) -> Result<(), SegmentError> {
        if !(MIN_SEGMENT_BYTES..=MAX_SEGMENT_BYTES).contains(&self.segment_bytes) {
            return Err(SegmentError::Invalid(format!(
                "segment_bytes {} is outside {MIN_SEGMENT_BYTES}..={MAX_SEGMENT_BYTES}",
                self.segment_bytes
            )));
        }
        if self.id_width == 0 || self.id_width > u8::MAX as usize {
            return Err(SegmentError::Invalid(format!(
                "id width {} is outside 1..=255",
                self.id_width
            )));
        }
        if self.path.file_name().is_none() {
            return Err(SegmentError::Invalid(format!(
                "store path {} has no file name",
                self.path.display()
            )));
        }
        Ok(())
    }

    /// `<path>.seg-NNNNNN`.
    pub(crate) fn segment_path(&self, number: u32) -> PathBuf {
        self.sibling(&format!("seg-{number:06}"))
    }

    /// `<path>.hint-NNNNNN`.
    pub(crate) fn hint_path(&self, number: u32) -> PathBuf {
        self.sibling(&format!("hint-{number:06}"))
    }

    fn sibling(&self, suffix: &str) -> PathBuf {
        let mut name = self.path.as_os_str().to_owned();
        name.push(".");
        name.push(suffix);
        PathBuf::from(name)
    }

    fn dir(&self) -> PathBuf {
        match self.path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        }
    }

    /// The store path's file name, which every sibling's name starts with.
    fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn expect<'a>(&'a self, number: u32, first_seq: u64, segment_len: u64) -> hint::Expect<'a> {
        hint::Expect {
            tag: self.tag,
            store_uuid: &self.store_uuid,
            segment: number,
            first_seq,
            segment_len,
            id_width: self.id_width,
        }
    }
}

/// Where an entry landed, and the `seq` it carries: what a key directory
/// stores for an id, and what [`SegmentLog::read`] checks against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Location {
    pub(crate) segment: u32,
    pub(crate) offset: u32,
    /// Payload length; 0 for a tombstone.
    pub(crate) len: u32,
    pub(crate) seq: u64,
}

/// One segment's rows as open found them, in file order.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SegmentRows {
    pub(crate) segment: u32,
    pub(crate) rows: Vec<Row>,
}

/// What [`SegmentLog::open`] returns: the log, every segment's rows for
/// the caller's key directory (§7.7 step 4), and what recovery did.
#[derive(Debug)]
pub(crate) struct Opened {
    pub(crate) log: SegmentLog,
    /// Oldest segment first; the last is the active segment.
    pub(crate) segments: Vec<SegmentRows>,
    /// Hints present but not trusted, so their segments were scanned.
    pub(crate) hints_rejected: u64,
    /// Bytes cut from the active segment's tail (§8.3).
    pub(crate) tail_bytes_dropped: u64,
}

/// Whether a segment the log knows about is still on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SegmentState {
    /// Sealed or active: on disk.
    Present,
    /// Unlinked, but the directory sync that makes the unlink durable has
    /// not succeeded, so after a crash the segment may still be there.
    Unlinked,
}

/// The segment taking appends.
#[derive(Debug)]
struct Active {
    number: u32,
    first_seq: u64,
    /// Opened for append; the handle every write and sync of this segment
    /// goes through.
    file: File,
    /// End of the last complete entry: where a failed write rolls back to.
    end: u64,
    /// Every entry of this segment, for its hint at seal or close.
    rows: Vec<Row>,
    /// Deferred entries written and not yet synced.
    pending: bool,
}

/// Everything appends change, behind one lock.
#[derive(Debug)]
struct Writer {
    segments: BTreeMap<u32, SegmentState>,
    active: Active,
    next_seq: u64,
    hint_failures: u64,
}

/// An open segment log. See the module docs.
#[derive(Debug)]
pub(crate) struct SegmentLog {
    config: LogConfig,
    writer: Mutex<Writer>,
    poisoned: AtomicBool,
}

impl SegmentLog {
    /// Create a new log: segment 1, empty, first `seq` 1.
    ///
    /// # Errors
    ///
    /// [`SegmentError::Invalid`] for bad options or when any segment of
    /// this path already exists; [`SegmentError::Io`] when creating the
    /// segment fails.
    pub(crate) fn create(config: LogConfig) -> Result<Self, SegmentError> {
        config.validate()?;
        remove_stale_temp_files(&config)?;
        if !list_segments(&config)?.is_empty() {
            return Err(SegmentError::Invalid(format!(
                "a segment log already exists at {}",
                config.path.display()
            )));
        }
        let active = create_segment(&config, 1, 1)?;
        let mut segments = BTreeMap::new();
        segments.insert(1, SegmentState::Present);
        Ok(Self::from_parts(config, segments, active, 1))
    }

    /// Open an existing log, applying the recovery rule (§8.3) and
    /// trusting only hints that pass every check (§7.4).
    ///
    /// # Errors
    ///
    /// [`SegmentError::Missing`] when no segment exists;
    /// [`SegmentError::Foreign`] for a segment of another store or schema;
    /// [`SegmentError::Corrupt`] for a bad entry in a sealed segment, or a
    /// short highest segment that is not a torn header;
    /// [`SegmentError::Io`] when a file cannot be read, truncated or synced.
    pub(crate) fn open(config: LogConfig) -> Result<Opened, SegmentError> {
        config.validate()?;
        remove_stale_temp_files(&config)?;
        let numbers = list_segments(&config)?;
        let Some(&highest) = numbers.last() else {
            return Err(SegmentError::Missing {
                path: config.path.clone(),
            });
        };
        let mut found = Vec::with_capacity(numbers.len());
        let mut hints_rejected = 0;
        let mut tail_bytes_dropped = 0;
        let mut hint_failures = 0;
        let mut recreate_active = false;
        for &number in &numbers {
            let is_active = number == highest;
            let Some(header) = read_segment_header(&config, number, is_active)? else {
                // A torn header on the highest segment, now deleted.
                recreate_active = true;
                continue;
            };
            let loaded = load_segment(&config, number, header, is_active)?;
            hints_rejected += u64::from(loaded.hint_rejected);
            tail_bytes_dropped += loaded.tail_dropped;
            hint_failures += u64::from(loaded.hint_failed);
            found.push(loaded);
        }

        let max_seen = found
            .iter()
            .flat_map(|segment| segment.rows.iter().map(|row| row.seq))
            .max()
            .unwrap_or(0);
        let mut segments = BTreeMap::new();
        for segment in &found {
            segments.insert(segment.number, SegmentState::Present);
        }

        let active = if recreate_active {
            // The previous segment, if any, stays sealed (§8.3).
            let first_seq = max_seen + 1;
            let file = create_segment(&config, highest, first_seq)?;
            segments.insert(highest, SegmentState::Present);
            found.push(LoadedSegment {
                number: highest,
                first_seq,
                len: SEGMENT_HEADER_LEN as u64,
                rows: Vec::new(),
                hint_rejected: false,
                hint_failed: false,
                tail_dropped: 0,
            });
            file
        } else {
            let last = found.last().ok_or_else(|| SegmentError::Missing {
                path: config.path.clone(),
            })?;
            // §7.7 step 6: the active segment's hint goes before the first
            // append, so it can never describe a longer file.
            remove_if_present(&config.hint_path(last.number), "remove active hint")?;
            sync_dir(
                &config.hint_path(last.number),
                "sync directory after removing active hint",
            )?;
            let path = config.segment_path(last.number);
            let file = OpenOptions::new()
                .append(true)
                .open(&path)
                .map_err(io_at(&path, "open active segment"))?;
            Active {
                number: last.number,
                first_seq: last.first_seq,
                file,
                end: last.len,
                rows: last.rows.clone(),
                pending: false,
            }
        };
        // §7.7 step 5. The design writes this as max(first_seq, max_seen) + 1;
        // a segment's first seq is the next seq at its creation and was never
        // assigned, so max(first_seq, max_seen + 1) gives the same guarantee
        // (no seq is ever reused, and the active segment's first seq survives
        // a dropped tombstone) without skipping a value on every reopen.
        let next_seq = active.first_seq.max(max_seen + 1);
        let mut log = Self::from_parts(config, segments, active, next_seq);
        if let Ok(writer) = log.writer.get_mut() {
            writer.hint_failures = hint_failures;
        }
        let segments = found
            .into_iter()
            .map(|segment| SegmentRows {
                segment: segment.number,
                rows: segment.rows,
            })
            .collect();
        Ok(Opened {
            log,
            segments,
            hints_rejected,
            tail_bytes_dropped,
        })
    }

    fn from_parts(
        config: LogConfig,
        segments: BTreeMap<u32, SegmentState>,
        active: Active,
        next_seq: u64,
    ) -> Self {
        Self {
            config,
            writer: Mutex::new(Writer {
                segments,
                active,
                next_seq,
                hint_failures: 0,
            }),
            poisoned: AtomicBool::new(false),
        }
    }

    /// Append an entry under the next `seq`, synced as `when` says. A put
    /// carries `payload`; a tombstone must carry none.
    ///
    /// # Errors
    ///
    /// [`SegmentError::Invalid`] for a wrong id width, a tombstone with a
    /// payload or a payload over `u32::MAX` bytes (nothing written);
    /// [`SegmentError::Io`] for a write that failed and was rolled back
    /// (nothing written, the log still good); [`SegmentError::Poisoned`]
    /// when the log was already poisoned, or this call poisoned it.
    pub(crate) fn append(
        &self,
        kind: EntryKind,
        id: &[u8],
        payload: &[u8],
        when: LogSync,
    ) -> Result<Location, SegmentError> {
        self.append_entry(kind, id, payload, None, when)
    }

    /// [`Self::append`] keeping a `seq` the entry already had: compaction
    /// copies a live entry forward with its `seq` unchanged (§7.8).
    ///
    /// # Errors
    ///
    /// As [`Self::append`], and [`SegmentError::Invalid`] for `seq` 0.
    pub(crate) fn append_with_seq(
        &self,
        kind: EntryKind,
        id: &[u8],
        payload: &[u8],
        seq: u64,
        when: LogSync,
    ) -> Result<Location, SegmentError> {
        if seq == 0 {
            return Err(SegmentError::Invalid("seq 0 is reserved".to_owned()));
        }
        self.append_entry(kind, id, payload, Some(seq), when)
    }

    fn append_entry(
        &self,
        kind: EntryKind,
        id: &[u8],
        payload: &[u8],
        keep_seq: Option<u64>,
        when: LogSync,
    ) -> Result<Location, SegmentError> {
        self.refuse_if_poisoned()?;
        if id.len() != self.config.id_width {
            return Err(SegmentError::Invalid(format!(
                "id is {} bytes, the log's ids are {}",
                id.len(),
                self.config.id_width
            )));
        }
        if kind == EntryKind::Tombstone && !payload.is_empty() {
            return Err(SegmentError::Invalid(
                "a tombstone carries no payload".to_owned(),
            ));
        }
        let len = u32::try_from(payload.len()).map_err(|_| {
            SegmentError::Invalid(format!(
                "payload of {} bytes exceeds the entry's u32 length",
                payload.len()
            ))
        })?;
        let mut writer = self.lock()?;
        let frame = frame_len(self.config.id_width, len);
        let full = writer.active.end + frame > u64::from(self.config.segment_bytes);
        if full && !writer.active.rows.is_empty() {
            self.seal_locked(&mut writer)?;
        }
        let seq = keep_seq.unwrap_or(writer.next_seq);
        let offset = u32::try_from(writer.active.end).map_err(|_| {
            SegmentError::Invalid(format!(
                "segment {} is past the u32 offset range",
                writer.active.number
            ))
        })?;
        let image = encode_entry(kind, id, seq, payload, len);
        self.write_locked(&mut writer, &image)?;
        let active = &mut writer.active;
        active.end += image.len() as u64;
        active.rows.push(Row {
            kind,
            id: id.to_vec(),
            seq,
            offset,
            len,
        });
        let location = Location {
            segment: active.number,
            offset,
            len,
            seq,
        };
        writer.next_seq = writer.next_seq.max(seq + 1);
        match when {
            LogSync::Now => self.sync_active_locked(&mut writer)?,
            LogSync::Deferred => writer.active.pending = true,
        }
        Ok(location)
    }

    /// Write `image` at the active segment's end. A failed write is rolled
    /// back to the last complete entry; a failed rollback poisons.
    fn write_locked(&self, writer: &mut Writer, image: &[u8]) -> Result<(), SegmentError> {
        let path = self.config.segment_path(writer.active.number);
        let (result, fail_truncate) = write_with_faults(&mut writer.active.file, image);
        let Err(write_error) = result else {
            return Ok(());
        };
        match roll_back(&path, writer.active.end, fail_truncate) {
            Ok(()) => Err(SegmentError::Io {
                path,
                op: "append entry (rolled back)",
                source: write_error,
            }),
            Err(truncate_error) => Err(self.poison(format!(
                "append to {} failed ({write_error}) and could not be rolled back ({truncate_error})",
                path.display()
            ))),
        }
    }

    fn sync_active_locked(&self, writer: &mut Writer) -> Result<(), SegmentError> {
        let path = self.config.segment_path(writer.active.number);
        sync_segment(&writer.active.file).map_err(|error| {
            self.poison(format!("sync_data of {} failed: {error}", path.display()))
        })?;
        writer.active.pending = false;
        Ok(())
    }

    /// Seal the active segment and start the next one (§8.2): sync it,
    /// write its hint, create the next segment. A failed sync or a failed
    /// create poisons; a failed hint is counted and left for the next open
    /// to rebuild, since a hint is only an accelerator.
    fn seal_locked(&self, writer: &mut Writer) -> Result<(), SegmentError> {
        self.sync_active_locked(writer)?;
        let sealed = &writer.active;
        let sealed_number = sealed.number;
        let image = hint::encode(
            &self
                .config
                .expect(sealed_number, sealed.first_seq, sealed.end),
            &sealed.rows,
        );
        if hint::install(&self.config.hint_path(sealed_number), &image).is_err() {
            writer.hint_failures += 1;
        }
        let number = sealed_number
            .checked_add(1)
            .ok_or_else(|| self.poison("segment numbers are exhausted".to_owned()))?;
        let first_seq = writer.next_seq;
        let file = create_segment(&self.config, number, first_seq)
            .map_err(|error| self.poison(format!("creating segment {number} failed: {error}")))?;
        writer.segments.insert(number, SegmentState::Present);
        writer.active = file;
        Ok(())
    }

    /// Seal the active segment now, if it holds any entry. Compaction and
    /// tests use it; appends seal on their own when a segment fills.
    ///
    /// # Errors
    ///
    /// [`SegmentError::Poisoned`] as for a seal inside an append.
    #[cfg(test)]
    pub(crate) fn seal(&self) -> Result<(), SegmentError> {
        self.refuse_if_poisoned()?;
        let mut writer = self.lock()?;
        if writer.active.rows.is_empty() {
            return Ok(());
        }
        self.seal_locked(&mut writer)
    }

    /// Make every deferred append durable, and retry the directory sync
    /// of any segment whose unlink is not yet durable.
    ///
    /// # Errors
    ///
    /// [`SegmentError::Poisoned`] when already poisoned or a `sync_data`
    /// fails; [`SegmentError::Io`] when a directory sync still fails (the
    /// segment then stays counted as present).
    pub(crate) fn sync(&self) -> Result<(), SegmentError> {
        self.refuse_if_poisoned()?;
        let mut writer = self.lock()?;
        if writer.active.pending {
            self.sync_active_locked(&mut writer)?;
        }
        let unlinked: Vec<u32> = writer
            .segments
            .iter()
            .filter(|(_, state)| **state == SegmentState::Unlinked)
            .map(|(&number, _)| number)
            .collect();
        for number in unlinked {
            sync_dir(
                &self.config.segment_path(number),
                "sync directory after unlinking a segment",
            )?;
            writer.segments.remove(&number);
        }
        Ok(())
    }

    /// Clean close (§8.2): sync, then write the active segment's hint so
    /// the next open need not scan it. A hint that fails to install is
    /// counted, not returned: the data is durable either way.
    ///
    /// # Errors
    ///
    /// As [`Self::sync`].
    pub(crate) fn close(self) -> Result<(), SegmentError> {
        self.sync()?;
        let mut writer = self.lock()?;
        let active = &writer.active;
        let image = hint::encode(
            &self
                .config
                .expect(active.number, active.first_seq, active.end),
            &active.rows,
        );
        if hint::install(&self.config.hint_path(active.number), &image).is_err() {
            writer.hint_failures += 1;
        }
        Ok(())
    }

    /// The payload of the put at `at`, checked: the frame's CRC holds, it
    /// is a put, and its id, `seq` and length are the ones expected. Any
    /// mismatch or I/O failure is [`SegmentError::Corrupt`] and poisons
    /// the log (§8.4); it is never another record's body or an older
    /// version of this one.
    ///
    /// # Errors
    ///
    /// As above.
    pub(crate) fn read(&self, at: &Location, id: &[u8]) -> Result<Vec<u8>, SegmentError> {
        let path = self.config.segment_path(at.segment);
        let corrupt = |cause: String| {
            self.poison(cause.clone());
            SegmentError::Corrupt {
                path: path.clone(),
                offset: u64::from(at.offset),
                cause,
            }
        };
        let head_len = frame_header_len(self.config.id_width);
        let mut frame = vec![0u8; head_len + at.len as usize];
        read_exact_at(&path, &mut frame, u64::from(at.offset))
            .map_err(|error| corrupt(format!("read failed: {error}")))?;
        let (head, payload) = frame.split_at(head_len);
        let header = split_frame_header(head, self.config.id_width)
            .ok_or_else(|| corrupt("short frame".to_owned()))?;
        #[cfg(feature = "test-support")]
        let injected =
            crate::test_support::take_fault(|fault| fault == crate::test_support::Fault::ReadCrc)
                .is_some();
        #[cfg(not(feature = "test-support"))]
        let injected = false;
        if injected || frame_crc(head, payload) != header.crc {
            return Err(corrupt("CRC mismatch".to_owned()));
        }
        if EntryKind::from_byte(header.kind) != Some(EntryKind::Put) {
            return Err(corrupt("entry is not a put".to_owned()));
        }
        if header.id != id {
            return Err(corrupt("entry belongs to another id".to_owned()));
        }
        if header.seq != at.seq {
            return Err(corrupt(format!(
                "entry has seq {}, the live version is {}",
                header.seq, at.seq
            )));
        }
        if header.len != at.len {
            return Err(corrupt(
                "entry length differs from the key directory's".to_owned(),
            ));
        }
        Ok(payload.to_vec())
    }

    /// Delete a sealed segment (§7.8 steps 4–5): its hint, a directory
    /// sync, the segment, another directory sync. Until that last sync
    /// succeeds the segment still counts as present ([`Self::is_oldest`]),
    /// and [`Self::sync`] retries it.
    ///
    /// # Errors
    ///
    /// [`SegmentError::Invalid`] for the active segment or an unknown one;
    /// [`SegmentError::Io`] when a removal or directory sync fails.
    pub(crate) fn remove_segment(&self, number: u32) -> Result<(), SegmentError> {
        self.refuse_if_poisoned()?;
        let mut writer = self.lock()?;
        if number == writer.active.number {
            return Err(SegmentError::Invalid(format!(
                "segment {number} is active and cannot be removed"
            )));
        }
        if !writer.segments.contains_key(&number) {
            return Err(SegmentError::Invalid(format!("no segment {number}")));
        }
        let hint_path = self.config.hint_path(number);
        remove_if_present(&hint_path, "remove hint")?;
        sync_dir(&hint_path, "sync directory after removing a hint")?;
        let path = self.config.segment_path(number);
        remove_if_present(&path, "remove segment")?;
        writer.segments.insert(number, SegmentState::Unlinked);
        #[cfg(feature = "test-support")]
        if crate::test_support::take_fault(|fault| fault == crate::test_support::Fault::SkipDirSync)
            .is_some()
        {
            return Err(SegmentError::Io {
                path,
                op: "sync directory after unlinking a segment",
                source: io::Error::other("injected: directory sync skipped"),
            });
        }
        sync_dir(&path, "sync directory after unlinking a segment")?;
        writer.segments.remove(&number);
        Ok(())
    }

    /// Whether no segment older than `number` may still exist, counting
    /// any whose unlink is not yet durable. Compaction drops a tombstone
    /// only from the oldest segment (§7.8).
    ///
    /// # Errors
    ///
    /// [`SegmentError::Poisoned`] if the writer lock was poisoned by a
    /// panic.
    pub(crate) fn is_oldest(&self, number: u32) -> Result<bool, SegmentError> {
        let writer = self.lock()?;
        Ok(writer.segments.range(..number).next().is_none())
    }

    /// Whether segment `number`'s file is unlinked: its removal is done,
    /// durable or not ([`Self::is_oldest`] still counts it until durable).
    ///
    /// # Errors
    ///
    /// As [`Self::is_oldest`].
    pub(crate) fn is_unlinked(&self, number: u32) -> Result<bool, SegmentError> {
        Ok(self.lock()?.segments.get(&number) != Some(&SegmentState::Present))
    }

    /// Every segment number still counted as present, oldest first.
    ///
    /// # Errors
    ///
    /// As [`Self::is_oldest`].
    #[cfg(test)]
    pub(crate) fn segment_numbers(&self) -> Result<Vec<u32>, SegmentError> {
        Ok(self.lock()?.segments.keys().copied().collect())
    }

    /// The `seq` the next [`Self::append`] assigns.
    ///
    /// # Errors
    ///
    /// As [`Self::is_oldest`].
    #[cfg(test)]
    pub(crate) fn next_seq(&self) -> Result<u64, SegmentError> {
        Ok(self.lock()?.next_seq)
    }

    /// Hints that failed to install since open (each segment is then
    /// scanned, and its hint rebuilt, at the next open).
    ///
    /// # Errors
    ///
    /// As [`Self::is_oldest`].
    #[cfg(test)]
    pub(crate) fn hint_failures(&self) -> Result<u64, SegmentError> {
        Ok(self.lock()?.hint_failures)
    }

    /// Whether a failed truncate, sync or read poisoned the log.
    pub(crate) fn is_poisoned(&self) -> bool {
        self.poisoned.load(Ordering::Acquire)
    }

    /// The segment taking appends.
    ///
    /// # Errors
    ///
    /// As [`Self::is_oldest`].
    pub(crate) fn active_segment(&self) -> Result<u32, SegmentError> {
        Ok(self.lock()?.active.number)
    }

    /// Every entry of sealed segment `number`, by a full scan (compaction
    /// reads a segment this way, never through its hint). Any bad entry is
    /// [`SegmentError::Corrupt`]: a sealed segment was synced before it
    /// was sealed (§8.3).
    ///
    /// # Errors
    ///
    /// As above, [`SegmentError::Invalid`] for the active segment, and
    /// [`SegmentError::Io`] when the file cannot be read.
    pub(crate) fn rows_of(&self, number: u32) -> Result<Vec<Row>, SegmentError> {
        if number == self.active_segment()? {
            return Err(SegmentError::Invalid(format!(
                "segment {number} is active; only a sealed segment is read whole"
            )));
        }
        let path = self.config.segment_path(number);
        let len = std::fs::metadata(&path)
            .map_err(io_at(&path, "stat segment"))?
            .len();
        let mut rows = Vec::new();
        let end = format::scan(&path, len, self.config.id_width, &mut |row| rows.push(row))?;
        if let Some((offset, cause)) = end.bad {
            return Err(SegmentError::Corrupt {
                path,
                offset,
                cause: format!("{cause} in a sealed segment"),
            });
        }
        Ok(rows)
    }

    /// The payload of every live put in `at`, in the order given, through
    /// one handle per segment: the sequential pass `for_each_overlaid` and
    /// compaction use (§7.7). Each entry is checked as [`Self::read`]
    /// checks it.
    ///
    /// # Errors
    ///
    /// As [`Self::read`], or whatever `f` returns.
    pub(crate) fn read_each<E: From<SegmentError>>(
        &self,
        at: &[(Location, Vec<u8>)],
        f: &mut EachEntry<'_, E>,
    ) -> Result<(), E> {
        for (location, id) in at {
            let payload = self.read(location, id)?;
            f(id, payload)?;
        }
        Ok(())
    }
}

/// What [`SegmentLog::read_each`] calls for each entry: its id and payload.
pub(crate) type EachEntry<'a, E> = dyn FnMut(&[u8], Vec<u8>) -> Result<(), E> + 'a;

/// Whether any segment file exists for the store at `path`.
///
/// # Errors
///
/// [`SegmentError::Io`] when the directory cannot be listed.
pub(crate) fn exists(path: &Path) -> Result<bool, SegmentError> {
    Ok(!list_segments(&probe_config(path))?.is_empty())
}

/// The store UUID in the header of the lowest-numbered segment at `path`,
/// `None` when there is no segment or it is too short to carry one (a torn
/// first segment, which open recreates).
///
/// # Errors
///
/// [`SegmentError::Io`] when the directory or the segment cannot be read.
pub(crate) fn read_store_uuid(path: &Path) -> Result<Option<[u8; UUID_LEN]>, SegmentError> {
    let config = probe_config(path);
    let Some(&lowest) = list_segments(&config)?.first() else {
        return Ok(None);
    };
    let segment = config.segment_path(lowest);
    let mut bytes = Vec::with_capacity(format::SEGMENT_HEADER_LEN);
    File::open(&segment)
        .and_then(|file| {
            file.take(format::SEGMENT_HEADER_LEN as u64)
                .read_to_end(&mut bytes)
        })
        .map_err(io_at(&segment, "read segment header"))?;
    let Some(uuid) = bytes.get(format::SEGMENT_HEADER_LEN - UUID_LEN..format::SEGMENT_HEADER_LEN)
    else {
        return Ok(None);
    };
    let mut out = [0u8; UUID_LEN];
    out.copy_from_slice(uuid);
    Ok(Some(out))
}

/// A config that can name and list this store's files, for the probes
/// above; its tag, UUID and sizes are never used.
fn probe_config(path: &Path) -> LogConfig {
    LogConfig {
        path: path.to_path_buf(),
        tag: "",
        store_uuid: [0; UUID_LEN],
        id_width: 1,
        segment_bytes: MIN_SEGMENT_BYTES,
    }
}

impl SegmentLog {
    fn lock(&self) -> Result<MutexGuard<'_, Writer>, SegmentError> {
        self.writer.lock().map_err(|_| {
            self.poison("the segment writer's lock was poisoned by a panic".to_owned())
        })
    }

    /// Poison the log: every later append, seal and sync refuses.
    pub(crate) fn poison(&self, cause: String) -> SegmentError {
        self.poisoned.store(true, Ordering::Release);
        SegmentError::Poisoned { cause }
    }

    fn refuse_if_poisoned(&self) -> Result<(), SegmentError> {
        if self.is_poisoned() {
            return Err(SegmentError::Poisoned {
                cause: "an earlier truncate, sync or read failed".to_owned(),
            });
        }
        Ok(())
    }
}

/// One segment as open loaded it.
#[derive(Debug)]
struct LoadedSegment {
    number: u32,
    first_seq: u64,
    /// Length after any tail truncation.
    len: u64,
    rows: Vec<Row>,
    hint_rejected: bool,
    hint_failed: bool,
    tail_dropped: u64,
}

/// A segment's header as found on disk.
#[derive(Clone, Copy, Debug)]
struct SegmentHeader {
    first_seq: u64,
    len: u64,
}

/// Read and check segment `number`'s header. `Ok(None)` means it was the
/// highest segment with a torn header, which this deleted (§8.3).
fn read_segment_header(
    config: &LogConfig,
    number: u32,
    is_highest: bool,
) -> Result<Option<SegmentHeader>, SegmentError> {
    let path = config.segment_path(number);
    let mut file = File::open(&path).map_err(io_at(&path, "open segment"))?;
    let len = file.metadata().map_err(io_at(&path, "stat segment"))?.len();
    let mut header = vec![0u8; SEGMENT_HEADER_LEN.min(len as usize)];
    file.read_exact(&mut header)
        .map_err(io_at(&path, "read segment header"))?;
    drop(file);
    if header.len() < SEGMENT_HEADER_LEN {
        if is_highest && format::is_header_prefix(&header, config.tag, &config.store_uuid) {
            std::fs::remove_file(&path).map_err(io_at(&path, "remove torn segment"))?;
            sync_dir(&path, "sync directory after removing a torn segment")?;
            return Ok(None);
        }
        return Err(SegmentError::Corrupt {
            path,
            offset: 0,
            cause: format!("segment is {len} bytes, shorter than its header"),
        });
    }
    let first_seq = format::parse_header(&path, &header, config.tag, &config.store_uuid)?;
    Ok(Some(SegmentHeader { first_seq, len }))
}

/// Rows for one segment: from its hint when trusted, else from a scan
/// under the recovery rule.
fn load_segment(
    config: &LogConfig,
    number: u32,
    header: SegmentHeader,
    is_active: bool,
) -> Result<LoadedSegment, SegmentError> {
    let path = config.segment_path(number);
    let hint_path = config.hint_path(number);
    let expect = config.expect(number, header.first_seq, header.len);
    let hint_bytes = match std::fs::read(&hint_path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(io_at(&hint_path, "read hint")(error)),
    };
    let mut loaded = LoadedSegment {
        number,
        first_seq: header.first_seq,
        len: header.len,
        rows: Vec::new(),
        hint_rejected: false,
        hint_failed: false,
        tail_dropped: 0,
    };
    if let Some(bytes) = &hint_bytes {
        match hint::decode(bytes, &expect) {
            Ok(rows) => {
                loaded.rows = rows;
                return Ok(loaded);
            }
            Err(_) => loaded.hint_rejected = true,
        }
    }
    let mut rows = Vec::new();
    let end = format::scan(&path, header.len, config.id_width, &mut |row| {
        rows.push(row)
    })?;
    if let Some((offset, cause)) = end.bad {
        if !is_active {
            return Err(SegmentError::Corrupt {
                path,
                offset,
                cause: format!("{cause} in a sealed segment"),
            });
        }
        truncate_to(&path, end.valid_end)?;
        loaded.tail_dropped = header.len - end.valid_end;
        loaded.len = end.valid_end;
    }
    loaded.rows = rows;
    if !is_active {
        // A sealed segment that was scanned gets its hint (re)built.
        let image = hint::encode(&expect, &loaded.rows);
        loaded.hint_failed = hint::install(&hint_path, &image).is_err();
    }
    Ok(loaded)
}

/// Create segment `number` (§8.2): exclusive create, header, `sync_data`,
/// directory sync. Returns it as the active segment.
fn create_segment(config: &LogConfig, number: u32, first_seq: u64) -> Result<Active, SegmentError> {
    let path = config.segment_path(number);
    let mut file = OpenOptions::new()
        .append(true)
        .create_new(true)
        .open(&path)
        .map_err(io_at(&path, "create segment"))?;
    let header = encode_header(config.tag, &config.store_uuid, first_seq);
    file.write_all(&header)
        .map_err(io_at(&path, "write segment header"))?;
    sync_segment(&file).map_err(io_at(&path, "sync new segment"))?;
    sync_dir(&path, "sync directory after creating a segment")?;
    Ok(Active {
        number,
        first_seq,
        file,
        end: header.len() as u64,
        rows: Vec::new(),
        pending: false,
    })
}

/// Write `image`, applying any armed write fault. The flag says whether
/// the rollback that follows must fail too ([`Fault::SegmentTruncate`]).
///
/// [`Fault::SegmentTruncate`]: crate::test_support::Fault::SegmentTruncate
fn write_with_faults(file: &mut File, image: &[u8]) -> (io::Result<()>, bool) {
    #[cfg(feature = "test-support")]
    {
        use crate::test_support::{take_fault, Fault};
        let fault = take_fault(|fault| {
            matches!(fault, Fault::SegmentWritePrefix(_) | Fault::SegmentTruncate)
        });
        let (prefix, fail_truncate) = match fault {
            Some(Fault::SegmentWritePrefix(prefix)) => (Some(prefix), false),
            Some(Fault::SegmentTruncate) => (Some(image.len() / 2), true),
            _ => (None, false),
        };
        if let Some(prefix) = prefix {
            let partial = file.write_all(&image[..prefix.min(image.len())]);
            let error = partial
                .err()
                .unwrap_or_else(|| io::Error::other("injected segment partial write"));
            return (Err(error), fail_truncate);
        }
    }
    (file.write_all(image), false)
}

/// Cut a failed write back to `end` through a separate write handle (an
/// append handle cannot `set_len` on Windows), and sync the new length.
fn roll_back(path: &Path, end: u64, fail_truncate: bool) -> io::Result<()> {
    if fail_truncate {
        return Err(io::Error::other("injected segment truncate failure"));
    }
    let file = OpenOptions::new().write(true).open(path)?;
    file.set_len(end)?;
    file.sync_data()
}

/// Truncate the active segment's bad tail at open, and sync the length.
fn truncate_to(path: &Path, len: u64) -> Result<(), SegmentError> {
    let file = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(io_at(path, "open segment to truncate its tail"))?;
    file.set_len(len)
        .map_err(io_at(path, "truncate segment tail"))?;
    sync_segment(&file).map_err(io_at(path, "sync truncated segment"))
}

/// `sync_data` of a segment, through the handle that wrote it.
fn sync_segment(file: &File) -> io::Result<()> {
    #[cfg(feature = "test-support")]
    if crate::test_support::take_fault(|fault| fault == crate::test_support::Fault::SegmentSync)
        .is_some()
    {
        return Err(io::Error::other("injected segment sync failure"));
    }
    file.sync_data()
}

fn sync_dir(path: &Path, op: &'static str) -> Result<(), SegmentError> {
    sync_parent_dir(path).map_err(io_at(path, op))
}

fn remove_if_present(path: &Path, op: &'static str) -> Result<(), SegmentError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(io_at(path, op)(error)),
    }
}

fn io_at<'a>(path: &'a Path, op: &'static str) -> impl FnOnce(io::Error) -> SegmentError + 'a {
    move |source| SegmentError::Io {
        path: path.to_path_buf(),
        op,
        source,
    }
}

/// Segment numbers present for this path, ascending.
fn list_segments(config: &LogConfig) -> Result<Vec<u32>, SegmentError> {
    let prefix = format!("{}.seg-", config.file_name());
    let mut numbers = Vec::new();
    for name in sibling_names(config)? {
        let Some(digits) = name.strip_prefix(&prefix) else {
            continue;
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(number) = digits.parse::<u32>() {
            numbers.push(number);
        }
    }
    numbers.sort_unstable();
    Ok(numbers)
}

/// Delete this log's leftover `*.tmp` files (§7.3), before anything else
/// at open or create. Only the log's own segment and hint temps: phase 3
/// widens this to the store's whole prefix.
fn remove_stale_temp_files(config: &LogConfig) -> Result<(), SegmentError> {
    let file = config.file_name();
    let prefixes = [format!("{file}.seg-"), format!("{file}.hint-")];
    let mut removed = false;
    for name in sibling_names(config)? {
        if name.ends_with(".tmp") && prefixes.iter().any(|prefix| name.starts_with(prefix)) {
            let path = config.dir().join(&name);
            remove_if_present(&path, "remove stale temp file")?;
            removed = true;
        }
    }
    if removed {
        sync_dir(&config.path, "sync directory after removing temp files")?;
    }
    Ok(())
}

fn sibling_names(config: &LogConfig) -> Result<Vec<String>, SegmentError> {
    let dir = config.dir();
    let entries = std::fs::read_dir(&dir).map_err(io_at(&dir, "list store directory"))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(io_at(&dir, "list store directory"))?;
        if let Some(name) = entry.file_name().to_str() {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

/// Fill `buf` from `path` at `offset`: a positional read on a per-call
/// handle (§7.5). Phase 3 may keep handles open on Unix.
fn read_exact_at(path: &Path, buf: &mut [u8], offset: u64) -> io::Result<()> {
    let file = File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.read_exact_at(buf, offset)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < buf.len() {
            let n = file.seek_read(&mut buf[done..], offset + done as u64)?;
            if n == 0 {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
            }
            done += n;
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        use std::io::{Seek, SeekFrom};
        let mut file = file;
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(buf)
    }
}

#[cfg(test)]
mod tests;
