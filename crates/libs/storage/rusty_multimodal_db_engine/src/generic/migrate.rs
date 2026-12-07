//! Migration between the two body layouts (paged-records design §11,
//! ADR-0139): [`migrate_to_segments`] copies a map-layout store into a
//! fresh segment store, and [`migrate_to_map`] is its reverse, the rollback
//! once a consumer has accepted writes on the segment store. Both ship with
//! phase 3 and are removed with the map layout in phase 5.
//!
//! Each tool writes only into a fresh `dst` and never writes to `src`. The
//! operator swaps paths afterwards (ADR-0066). Both take `<dst>.lock` first
//! and hold that one lock until they return, so a
//! [`SegmentStore::open_segments`] of `dst`, from this process or another,
//! returns [`DurabilityError::Locked`] for the whole run.
//!
//! What each tool copies: the core store (its slot file, and its bodies in
//! the companion blob and insert log, or in segments and hints) is rebuilt
//! in the target layout. Every other file of the store, `<path>.<suffix>`
//! (per-field slot files, edge blobs and logs, the label manifest), holds
//! nothing that depends on the body layout and is copied byte for byte,
//! never hard-linked. Lock files and `*.tmp` files are never copied.
//!
//! A run that fails leaves whatever it wrote in `dst`, and the emptiness
//! rule then refuses the next run: delete `dst`'s files, keeping `src`, and
//! run again. `src` is untouched either way.

use super::mmap_field::MmapFieldValue;
use super::mmap_store::GenericMmapStore;
use super::query::{AllIds, ForEachRecord, GetById, Insert};
use super::segment_log::heap::acquire_lock;
use super::segment_store::{HeapOptions, SegmentStore};
use super::store::{Flush, GroupCommit};
use super::traits::{IndexedField, ScannableField, SchemaTag};
use super::InsertError;
use crate::dir_lock::DirLock;
use crate::durability::{sync_parent_dir, DurabilityError};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What a migration did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct MigrationReport {
    /// Records written to `dst` and verified against `src`.
    pub records: u64,
    /// Files copied unchanged from `src` to `dst`: everything of the store
    /// other than its core body files (see the module docs).
    pub files_copied: u64,
    /// Bytes in those copied files.
    pub bytes_copied: u64,
}

/// The points a migration passes, in order, for tests that check the lock
/// holds at each (PAGED-T7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// `<dst>.lock` is held and `dst` is known to be empty (§11 step 1).
    Locked,
    /// `dst`'s core store is written (step 3).
    Written,
    /// The rest of the store's files are copied (step 3).
    Copied,
    /// Every file and the directory are synced (step 4).
    Synced,
    /// `dst` is reopened and about to be verified (step 5).
    Reopened,
}

/// Which way a migration goes: decides which of `src`'s files are the core
/// store, rebuilt rather than copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    ToSegments,
    ToMap,
}

/// Copy the map-layout store at `src` into a new segment store at `dst`
/// (paged-records design §11), then verify `dst` record for record.
///
/// `src` and `dst` are store paths (`<path>` prefixes). `src` is read
/// without being written. Its writers are not excluded by the engine: an
/// old-layout store has no engine-owned lock, so the caller must hold the
/// consumer's own lock on `src` for the whole call.
///
/// # Errors
///
/// - [`DurabilityError::InvalidOptions`] for an out-of-range
///   `segment_bytes` or overlapping source and destination prefixes;
/// - [`DurabilityError::Locked`] when another store holds `<dst>.lock`;
/// - [`DurabilityError::Io`] with [`std::io::ErrorKind::AlreadyExists`]
///   when any file of `dst` exists other than an empty lock file left by an
///   earlier run;
/// - [`DurabilityError::LayoutMismatch`] when `src` is already a segment
///   store;
/// - [`DurabilityError::Io`] with [`std::io::ErrorKind::InvalidData`] when
///   verification finds `dst` differs from `src`;
/// - anything reading `src` or writing `dst` returns.
pub fn migrate_to_segments<R, IndexMarker, ScanMarker>(
    src: &Path,
    dst: &Path,
    opts: HeapOptions,
) -> Result<MigrationReport, DurabilityError>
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
    migrate_to_segments_observed::<R, IndexMarker, ScanMarker>(src, dst, opts, &mut |_| {})
}

/// [`migrate_to_segments`], calling `observe` at each [`Step`].
pub(crate) fn migrate_to_segments_observed<R, IndexMarker, ScanMarker>(
    src: &Path,
    dst: &Path,
    opts: HeapOptions,
    observe: &mut dyn FnMut(Step),
) -> Result<MigrationReport, DurabilityError>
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
    opts.validate()?;
    reject_overlapping_paths(src, dst)?;
    let lock = lock_empty_target(dst)?;
    observe(Step::Locked);

    let records = GenericMmapStore::<R, IndexMarker, ScanMarker>::read_overlaid_records(src)?;
    let mut store = SegmentStore::<R, IndexMarker, ScanMarker>::create_locked(dst, lock, opts)?;
    // One sync for the whole copy, not one per record.
    store.defer_sync();
    for record in &records {
        store.insert(record.clone()).map_err(|error| match error {
            InsertError::Duplicate(id) => {
                mismatch(format!("{} holds id {} twice", src.display(), id_hex(&id)))
            }
            InsertError::Durability(error) => error,
        })?;
    }
    store.commit()?;
    observe(Step::Written);

    let (files_copied, bytes_copied) = copy_companions(src, dst, Direction::ToSegments)?;
    observe(Step::Copied);
    sync_store_files(dst)?;
    observe(Step::Synced);

    let store = store.reopen()?;
    observe(Step::Reopened);
    let mut expected = encode_by_id(records)?;
    let count = expected.len() as u64;
    store.for_each_overlaid(&mut |record| match expected.remove(&record.id()) {
        Some(bytes) if bytes == crate::codec::encode(&record)? => Ok(()),
        Some(_) => Err(mismatch(format!(
            "record {} differs after migration",
            id_hex(&record.id())
        ))),
        None => Err(mismatch(format!(
            "record {} is in {} but not in {}",
            id_hex(&record.id()),
            dst.display(),
            src.display()
        ))),
    })?;
    if !expected.is_empty() {
        return Err(mismatch(format!(
            "{} records of {} are missing from {}",
            expected.len(),
            src.display(),
            dst.display()
        )));
    }
    // Dropping the store releases `<dst>.lock` (step 6).
    drop(store);
    Ok(MigrationReport {
        records: count,
        files_copied,
        bytes_copied,
    })
}

/// Copy the segment store at `src` into a new map-layout store at `dst`,
/// then verify `dst` record for record: the rollback once a consumer has
/// accepted writes on the segment store (paged-records design §11). Run it
/// on a stopped consumer.
///
/// `src` is opened with [`SegmentStore::open_segments`], which takes
/// `<src>.lock` for the whole call, and closed cleanly at the end. Its
/// records are never written; like any open, it drops the active
/// segment's hint, which the clean close writes again, including on errors
/// after opening the source. A refused destination never opens `src`.
/// `dst` is written through
/// [`GenericMmapStore::create`] and verified through
/// [`GenericMmapStore::open_portable`]. The empty `<dst>.lock` this leaves
/// is harmless; backup skips it.
///
/// # Errors
///
/// - [`DurabilityError::InvalidOptions`] for overlapping source and
///   destination prefixes or an out-of-range `segment_bytes`;
/// - [`DurabilityError::Locked`] when another store holds `<src>.lock` or
///   `<dst>.lock`;
/// - [`DurabilityError::NeedsMigration`] when `src` is a map-layout store;
/// - [`DurabilityError::Io`] with [`std::io::ErrorKind::AlreadyExists`]
///   when any file of `dst` exists other than an empty lock file;
/// - [`DurabilityError::Io`] with [`std::io::ErrorKind::InvalidData`] when
///   verification finds `dst` differs from `src`;
/// - anything opening `src` or writing `dst` returns.
pub fn migrate_to_map<R, IndexMarker, ScanMarker>(
    src: &Path,
    dst: &Path,
    opts: HeapOptions,
) -> Result<MigrationReport, DurabilityError>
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
    migrate_to_map_observed::<R, IndexMarker, ScanMarker>(src, dst, opts, &mut |_| {})
}

/// [`migrate_to_map`], calling `observe` at each [`Step`].
pub(crate) fn migrate_to_map_observed<R, IndexMarker, ScanMarker>(
    src: &Path,
    dst: &Path,
    opts: HeapOptions,
    observe: &mut dyn FnMut(Step),
) -> Result<MigrationReport, DurabilityError>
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
    opts.validate()?;
    reject_overlapping_paths(src, dst)?;
    // Refuse the destination before opening (and changing the active hint of)
    // the source. Keep both locks until the source has been closed cleanly.
    let _lock = lock_empty_target(dst)?;
    let source = SegmentStore::<R, IndexMarker, ScanMarker>::open_segments(src, opts)?;
    observe(Step::Locked);

    // All fallible work after open stays inside this closure: `?` must never
    // bypass the clean close that restores the source's active hint.
    let result = (|| {
        let mut records = Vec::with_capacity(source.id_count());
        source.for_each_overlaid(&mut |record| {
            records.push(record);
            Ok(())
        })?;
        let written = GenericMmapStore::<R, IndexMarker, ScanMarker>::create(records, dst)?;
        written.flush()?;
        drop(written);
        observe(Step::Written);

        let (files_copied, bytes_copied) = copy_companions(src, dst, Direction::ToMap)?;
        observe(Step::Copied);
        sync_store_files(dst)?;
        observe(Step::Synced);

        let reopened = GenericMmapStore::<R, IndexMarker, ScanMarker>::open_portable(dst)?;
        observe(Step::Reopened);
        #[cfg(feature = "test-support")]
        if crate::test_support::take_fault(|fault| {
            fault == crate::test_support::Fault::MigrationVerify
        })
        .is_some()
        {
            return Err(mismatch("injected verification failure".into()));
        }
        let mut seen = 0u64;
        source.for_each_overlaid(&mut |record| {
            let id = record.id();
            let Some(copy) = reopened.get(id) else {
                return Err(mismatch(format!(
                    "record {} of {} is missing from {}",
                    id_hex(&id),
                    src.display(),
                    dst.display()
                )));
            };
            if crate::codec::encode(&copy)? != crate::codec::encode(&record)? {
                return Err(mismatch(format!(
                    "record {} differs after migration",
                    id_hex(&id)
                )));
            }
            seen += 1;
            Ok(())
        })?;
        if seen != reopened.id_count() as u64 {
            return Err(mismatch(format!(
                "{} holds {} records, {} holds {seen}",
                dst.display(),
                reopened.id_count(),
                src.display()
            )));
        }
        Ok(MigrationReport {
            records: seen,
            files_copied,
            bytes_copied,
        })
    })();
    // Report a close failure even if migration failed too: source preservation
    // cannot be claimed if restoring its hint failed.
    source.close()?;
    result
}

/// Store file sets must be disjoint before any lock or output is created.
/// Match the target emptiness rule (any filename prefix), and resolve directory
/// aliases so `dir/tasks` and `dir/./tasks.new` cannot evade the check.
fn reject_overlapping_paths(src: &Path, dst: &Path) -> Result<(), DurabilityError> {
    let (src_dir, src_file) = split(src)?;
    let (dst_dir, dst_file) = split(dst)?;
    let src_dir = resolve_directory(&src_dir)?;
    let dst_dir = resolve_directory(&dst_dir)?;
    if same_name(src_dir.as_os_str(), dst_dir.as_os_str())?
        && (name_starts_with(src_file.as_ref(), dst_file.as_ref())?
            || name_starts_with(dst_file.as_ref(), src_file.as_ref())?)
    {
        return Err(DurabilityError::InvalidOptions(format!(
            "migration source {} and destination {} have overlapping store prefixes",
            src.display(),
            dst.display()
        )));
    }
    Ok(())
}

/// Resolve existing symlinks without making missing destination parents. Walk
/// components in order so `existing-symlink/..` follows filesystem semantics,
/// while `missing/../tasks` still resolves to the existing ancestor's `tasks`.
fn resolve_directory(path: &Path) -> Result<PathBuf, DurabilityError> {
    use std::path::Component;
    let mut resolved = PathBuf::new();
    for component in std::path::absolute(path)?.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(part) => {
                resolved.push(part);
                match std::fs::canonicalize(&resolved) {
                    Ok(existing) => resolved = existing,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
            }
            Component::Prefix(_) | Component::RootDir => resolved.push(component.as_os_str()),
        }
    }
    Ok(resolved)
}

#[cfg(not(windows))]
fn same_name(left: &std::ffi::OsStr, right: &std::ffi::OsStr) -> std::io::Result<bool> {
    Ok(left == right)
}

#[cfg(not(windows))]
fn name_starts_with(name: &std::ffi::OsStr, prefix: &std::ffi::OsStr) -> std::io::Result<bool> {
    Ok(name
        .as_encoded_bytes()
        .starts_with(prefix.as_encoded_bytes()))
}

// Conservatively treat Windows names as case-insensitive even on a directory
// configured to be case-sensitive. Use the OS uppercase table rather than
// locale-dependent or ASCII-only folding for aliases of Unicode filenames.
#[cfg(windows)]
fn same_name(left: &std::ffi::OsStr, right: &std::ffi::OsStr) -> std::io::Result<bool> {
    use std::os::windows::ffi::OsStrExt;
    windows_equal(
        &left.encode_wide().collect::<Vec<_>>(),
        &right.encode_wide().collect::<Vec<_>>(),
    )
}

#[cfg(windows)]
fn name_starts_with(name: &std::ffi::OsStr, prefix: &std::ffi::OsStr) -> std::io::Result<bool> {
    use std::os::windows::ffi::OsStrExt;
    let name: Vec<_> = name.encode_wide().collect();
    let prefix: Vec<_> = prefix.encode_wide().collect();
    match name.get(..prefix.len()) {
        Some(start) => windows_equal(start, &prefix),
        None => Ok(false),
    }
}

/// Compare two UTF-16 names the way NTFS matches them, via `CompareStringOrdinal`.
///
/// Why a direct FFI declaration rather than an existing helper: nothing in the
/// workspace compares names case-insensitively the way the filesystem does.
/// `platform-windows` and `rusty_win32` expose no string comparison, and Rust's
/// `eq_ignore_ascii_case` misses non-ASCII aliases while `to_uppercase` is not
/// the OS's ordinal uppercase table. Taking `windows-sys` (or `platform-windows`)
/// for one kernel32 function would break this crate's deliberately
/// dependency-pinned manifest; the crate already declares kernel32 directly in
/// `benches/gate_support`. `CompareStringOrdinal` with `bIgnoreCase = TRUE` is
/// the documented API for file-name comparison and does not depend on locale.
#[cfg(windows)]
fn windows_equal(left: &[u16], right: &[u16]) -> std::io::Result<bool> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CompareStringOrdinal(
            left: *const u16,
            left_len: i32,
            right: *const u16,
            right_len: i32,
            ignore_case: i32,
        ) -> i32;
    }
    let length = |units: &[u16]| {
        i32::try_from(units.len()).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "migration path is too long",
            )
        })
    };
    // SAFETY: both pointers refer to live UTF-16 slices of the supplied lengths;
    // the API reads them for this call only. 1 is the documented TRUE value.
    let result = unsafe {
        CompareStringOrdinal(
            left.as_ptr(),
            length(left)?,
            right.as_ptr(),
            length(right)?,
            1,
        )
    };
    match result {
        0 => Err(std::io::Error::last_os_error()),
        2 => Ok(true), // CSTR_EQUAL
        _ => Ok(false),
    }
}

/// Take `<dst>.lock`, then refuse if any file of `dst` exists other than
/// that lock file (§11 step 1). A lock file an earlier run left is empty
/// and is reused.
///
/// "Of `dst`" is any name starting with `dst`'s file name, the server's
/// own `table_files` rule, so nothing the server would back up as part of
/// `dst` is ever mixed into it.
fn lock_empty_target(dst: &Path) -> Result<DirLock, DurabilityError> {
    let lock = acquire_lock(dst)?;
    let (dir, file) = split(dst)?;
    let lock_name = format!("{file}.lock");
    for entry in read_dir(&dir)? {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name_starts_with(name.as_ref(), file.as_ref())?
            && !same_name(name.as_ref(), lock_name.as_ref())?
        {
            return Err(DurabilityError::Io(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!(
                    "migration target {} is not empty: {} exists",
                    dst.display(),
                    dir.join(&name).display()
                ),
            )));
        }
    }
    Ok(lock)
}

/// Copy every file of `src` other than its core store to the same suffix
/// under `dst`, syncing each copy. Returns the files and bytes copied.
fn copy_companions(
    src: &Path,
    dst: &Path,
    direction: Direction,
) -> Result<(u64, u64), DurabilityError> {
    let (src_dir, src_file) = split(src)?;
    let dst_path = dst.as_os_str().to_owned();
    let prefix = format!("{src_file}.");
    let mut files = 0u64;
    let mut bytes = 0u64;
    let mut entries: Vec<_> = read_dir(&src_dir)?
        .into_iter()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let suffix = name.strip_prefix(&prefix)?.to_owned();
            Some((entry, suffix))
        })
        .collect();
    // A stable order, so a failure part-way is reproducible.
    entries.sort_by(|a, b| a.1.cmp(&b.1));
    for (entry, suffix) in entries {
        if !is_companion(&suffix, direction) || !entry.file_type()?.is_file() {
            continue;
        }
        let mut target = dst_path.clone();
        target.push(".");
        target.push(&suffix);
        let target = PathBuf::from(target);
        bytes += std::fs::copy(entry.path(), &target).map_err(|error| {
            std::io::Error::new(
                error.kind(),
                format!(
                    "copy {} to {}: {error}",
                    entry.path().display(),
                    target.display()
                ),
            )
        })?;
        files += 1;
    }
    Ok((files, bytes))
}

/// Whether `<path>.<suffix>` is a file migration copies unchanged, rather
/// than part of the core store it rebuilds or a file it never copies.
fn is_companion(suffix: &str, direction: Direction) -> bool {
    if suffix == "lock" || suffix.ends_with(".tmp") {
        return false;
    }
    let map_core = suffix == "records" || suffix == "inserts";
    let segment_core = is_numbered(suffix, "seg-") || is_numbered(suffix, "hint-");
    match direction {
        // A map-layout source has no segments: read_overlaid_records
        // refuses one that does before anything is copied.
        Direction::ToSegments => !map_core,
        Direction::ToMap => !segment_core && !map_core,
    }
}

/// `seg-NNNNNN` or `hint-NNNNNN`: the prefix, then only digits.
fn is_numbered(suffix: &str, prefix: &str) -> bool {
    suffix
        .strip_prefix(prefix)
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// `sync_all` every file of the store at `path` other than its lock, then
/// its directory (§11 step 4).
fn sync_store_files(path: &Path) -> Result<(), DurabilityError> {
    let (dir, file) = split(path)?;
    let lock_name = format!("{file}.lock");
    let prefix = format!("{file}.");
    for entry in read_dir(&dir)? {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = name == file || name.starts_with(&prefix);
        if !ours || name == lock_name || !entry.file_type()?.is_file() {
            continue;
        }
        // Write access, because Windows refuses to flush a read-only
        // handle; nothing is written through it.
        std::fs::OpenOptions::new()
            .write(true)
            .open(entry.path())?
            .sync_all()?;
    }
    sync_parent_dir(path)?;
    Ok(())
}

/// `path`'s directory and file name.
fn split(path: &Path) -> Result<(PathBuf, String), DurabilityError> {
    let file = path
        .file_name()
        .ok_or_else(|| {
            DurabilityError::InvalidOptions(format!(
                "store path {} has no file name",
                path.display()
            ))
        })?
        .to_string_lossy()
        .into_owned();
    let dir = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    Ok((dir, file))
}

fn read_dir(dir: &Path) -> Result<Vec<std::fs::DirEntry>, DurabilityError> {
    let list = |error: std::io::Error| {
        std::io::Error::new(error.kind(), format!("list {}: {error}", dir.display()))
    };
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(list)? {
        entries.push(entry.map_err(list)?);
    }
    Ok(entries)
}

/// Each record's encoding, keyed by id, for the streaming verify.
fn encode_by_id<R>(records: Vec<R>) -> Result<HashMap<R::Id, Vec<u8>>, DurabilityError>
where
    R: super::traits::Record + Serialize,
{
    let mut encoded = HashMap::with_capacity(records.len());
    for record in records {
        encoded.insert(record.id(), crate::codec::encode(&record)?);
    }
    Ok(encoded)
}

/// An id as hex of its little-endian bytes: ids need not be `Debug`.
fn id_hex<Id: MmapFieldValue>(id: &Id) -> String {
    let mut bytes = vec![0u8; Id::BYTE_WIDTH];
    id.write_le(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn mismatch(cause: String) -> DurabilityError {
    DurabilityError::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        format!("migration verify failed: {cause}"),
    ))
}

#[cfg(test)]
mod tests;
