//! `rusty_orch store migrate` and `rollback` (#1354 slice 2, plan
//! `docs/projects/let-em-loose/1354-orch-store-segments-plan.md` §4, §5):
//! copy every table of one store directory into a fresh directory in the
//! other body layout, verified record for record by the engine's
//! [`migrate_to_segments`] and [`migrate_to_map`].
//!
//! The order, for both directions:
//!
//! 1. Refuse a `dst` that exists and is not empty.
//! 2. Take `<src>/lock` (existing only) and `<dst>/lock`, and hold both to
//!    the end, so a running orch makes the command fail with
//!    [`StoreError::Locked`]. Refuse a `src` that holds a `migrating`
//!    marker or a file this module does not know.
//! 3. Migrate only: fold the legacy `assignments.mmap` into
//!    `assignments-v2.mmap` and retire it ([`crate::fold`], slice 1, D334
//!    E2), then clean-close each map-layout table by opening and dropping
//!    it, which runs the engine's recovery. The fold is the only write to
//!    `src` that adds records, and every goal's factory reads the same
//!    after it.
//!    Rollback's source is closed cleanly by [`migrate_to_map`] itself.
//! 4. Write `<dst>/migrating` and sync it and `dst` before any table file
//!    exists in `dst`. While it exists, [`crate::Store::open`] and every
//!    static reader refuse `dst`.
//! 5. Copy each table that has a file in `src`. A table with no file stays
//!    absent in `dst` (D381).
//! 6. Sync `dst`, write `<dst>/migration.json`, remove the marker and sync
//!    `dst` again. That removal is the cutover point.
//!
//! Any error stops the command and leaves `dst` marked: delete it and run
//! again. No record of `src` is changed either way.

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use rusty_multimodal_db_engine::dir_lock::{DirLock, DirLockError};
use rusty_multimodal_db_engine::durability::{sync_parent_dir, DurabilityError};
use rusty_multimodal_db_engine::generic::migrate::{migrate_to_map, migrate_to_segments};
use rusty_multimodal_db_engine::generic::segment_store::HeapOptions;
use rusty_multimodal_db_engine::generic::GenericMmapStore;

use crate::assignments::AssignmentRecord;
use crate::builder_keyed::BuilderKeyedRecord;
use crate::builder_launches::BuilderLaunchRecord;
use crate::builder_pids::BuilderPidsRecord;
use crate::builder_sessions::BuilderSessionRecord;
use crate::fold::{self, fold_legacy};
use crate::hunts::HuntRecord;
use crate::lens_records::LensRecordRecord;
use crate::lens_revisions::LensRevisionsRecord;
use crate::lens_states::LensStateRecord;
use crate::lessons::LessonRecord;
use crate::meters::MeterRecord;
use crate::probes::ProbeRecord;
use crate::questions::QuestionRecord;
use crate::record::{ById, GoalRecord, Revision};
use crate::settlements::SettlementSeenRecord;
use crate::shadows::ShadowRecord;
use crate::taints::TaintRecord;
use crate::watch::WatchRecord;
use crate::{OrchRecord, StoreError, LEGACY_ASSIGNMENTS_FILE, LOCK_FILE, MIGRATING_FILE};

pub use crate::fold::Folded;

/// What `dst` records about the run that made it.
const MIGRATION_FILE: &str = "migration.json";

/// The session tokens' directory and the gateway's revoked list sit in the
/// state dir beside the store (D362 item 9). It is not a table: `migrate`
/// and `rollback` leave it where it is and do not copy it.
const TOKENS_DIR: &str = "tokens";

/// The body layout a command writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// The paged-records segment layout (`migrate`).
    Segments,
    /// The map layout builds before #1354 slice 3 open (`rollback`).
    Map,
}

impl Layout {
    fn name(self) -> &'static str {
        match self {
            Self::Segments => "segments",
            Self::Map => "map",
        }
    }
}

/// One table's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableReport {
    /// The table's file in the store directory.
    pub file: &'static str,
    /// Records copied and verified; `None` when `src` has no such table.
    pub records: Option<u64>,
}

/// What a finished migrate or rollback did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub to: Layout,
    /// The legacy table's fold, when `src` still had it (migrate only).
    pub folded: Option<Folded>,
    pub tables: Vec<TableReport>,
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} -> {} ({} layout), verified:",
            self.src.display(),
            self.dst.display(),
            self.to.name()
        )?;
        if let Some(fold) = &self.folded {
            writeln!(
                f,
                "  {LEGACY_ASSIGNMENTS_FILE}: {} v1 records folded into {}, retired as {}",
                fold.copied,
                crate::ASSIGNMENTS_FILE,
                fold.retired_as
            )?;
        }
        for t in &self.tables {
            match t.records {
                Some(n) => writeln!(f, "  {}: {n} records", t.file)?,
                None => writeln!(f, "  {}: absent", t.file)?,
            }
        }
        Ok(())
    }
}

/// Copy the map-layout store in `src` into a new segment-layout store in
/// `dst` (plan §4).
///
/// # Errors
///
/// [`StoreError::MigrationRefused`] for a non-empty `dst` or an unknown
/// file in `src`; [`StoreError::Corrupt`] when the legacy fold would
/// change a goal's factory; [`StoreError::Missing`] when `src` holds
/// no store; [`StoreError::Locked`] while orch runs on either directory;
/// [`StoreError::Migrating`] for an unfinished copy as `src`;
/// [`StoreError::Engine`] when a table fails to open, copy or verify (a
/// segment-layout table is `LayoutMismatch`).
pub fn to_segments(src: &Path, dst: &Path) -> Result<Report, StoreError> {
    run(src, dst, Layout::Segments, &sync_parent_dir)
}

/// Copy the segment-layout store in `src` into a new map-layout store in
/// `dst`: the rollback once orch has written to the migrated directory
/// (plan §5).
///
/// # Errors
///
/// As [`to_segments`]; a map-layout table is `NeedsMigration`, and a
/// legacy `assignments.mmap` is refused, never folded.
pub fn to_map(src: &Path, dst: &Path) -> Result<Report, StoreError> {
    run(src, dst, Layout::Map, &sync_parent_dir)
}

/// Copies one table between layouts, returning its verified record count.
type Copy = fn(&Path, &Path) -> Result<u64, DurabilityError>;
/// Opens one map-layout table and drops it: a clean close.
type Close = fn(&Path) -> Result<(), DurabilityError>;

/// One table of the store and its record type's copy and close functions.
struct Table {
    file: &'static str,
    to_segments: Copy,
    to_map: Copy,
    close_map: Close,
}

const fn table<R: OrchRecord>(file: &'static str) -> Table {
    Table {
        file,
        to_segments: copy_to_segments::<R>,
        to_map: copy_to_map::<R>,
        close_map: close_map::<R>,
    }
}

fn copy_to_segments<R: OrchRecord>(src: &Path, dst: &Path) -> Result<u64, DurabilityError> {
    Ok(migrate_to_segments::<R, ById, Revision>(src, dst, HeapOptions::default())?.records)
}

fn copy_to_map<R: OrchRecord>(src: &Path, dst: &Path) -> Result<u64, DurabilityError> {
    Ok(migrate_to_map::<R, ById, Revision>(src, dst, HeapOptions::default())?.records)
}

fn close_map<R: OrchRecord>(path: &Path) -> Result<(), DurabilityError> {
    drop(GenericMmapStore::<R, ById, Revision>::open_portable(path)?);
    Ok(())
}

/// Every table of the store (D381). A table added to
/// [`crate::Store`] without a row here makes `src` hold an unknown file,
/// which [`classify`] refuses, so it is never left behind silently.
const TABLES: [Table; 18] = [
    table::<GoalRecord>(crate::GOALS_FILE),
    table::<AssignmentRecord>(crate::ASSIGNMENTS_FILE),
    table::<MeterRecord>(crate::METERS_FILE),
    table::<TaintRecord>(crate::TAINTS_FILE),
    table::<ProbeRecord>(crate::PROBES_FILE),
    table::<HuntRecord>(crate::HUNTS_FILE),
    table::<LensStateRecord>(crate::LENS_STATES_FILE),
    table::<BuilderSessionRecord>(crate::BUILDER_SESSIONS_FILE),
    table::<BuilderLaunchRecord>(crate::BUILDER_LAUNCH_FILE),
    table::<BuilderKeyedRecord>(crate::BUILDER_KEYED_FILE),
    table::<BuilderPidsRecord>(crate::BUILDER_PIDS_FILE),
    table::<LensRevisionsRecord>(crate::LENS_REVISIONS_FILE),
    table::<WatchRecord>(crate::WATCH_FILE),
    table::<LensRecordRecord>(crate::LENS_RECORDS_FILE),
    table::<LessonRecord>(crate::LESSONS_FILE),
    table::<SettlementSeenRecord>(crate::SETTLEMENTS_FILE),
    table::<ShadowRecord>(crate::SHADOWS_FILE),
    table::<QuestionRecord>(crate::QUESTIONS_FILE),
];

/// The file of every table, for the layout check in [`crate::Store::open`].
pub(crate) fn table_files() -> impl Iterator<Item = &'static str> {
    TABLES.iter().map(|t| t.file)
}

/// Syncs the directory holding a path; a seam for the marker crash test
/// (D380).
type SyncDir<'a> = &'a dyn Fn(&Path) -> io::Result<()>;

fn run(src: &Path, dst: &Path, to: Layout, sync_dir: SyncDir<'_>) -> Result<Report, StoreError> {
    refuse_non_empty(dst)?;
    let _src_lock = DirLock::acquire_existing(src, LOCK_FILE).map_err(|e| match e {
        DirLockError::Io(path, e) if e.kind() == io::ErrorKind::NotFound => {
            StoreError::Missing(path)
        }
        e => e.into(),
    })?;
    crate::refuse_migrating(src)?;
    refuse_nested(src, dst)?;
    let _dst_lock = DirLock::acquire(dst, LOCK_FILE)?;
    // Checked again under the lock, so nothing got in after step 1.
    refuse_non_empty(dst)?;
    // Every name is checked before the fold can write, so a refusal
    // leaves `src` exactly as it was.
    let present = classify(src, to)?;
    let folded = match to {
        Layout::Segments => fold_legacy(src, &today())?,
        Layout::Map => None,
    };
    // The fold may have created `assignments-v2.mmap`: copy what is there now.
    let present = match folded {
        Some(_) => classify(src, to)?,
        None => present,
    };

    if to == Layout::Segments {
        for t in TABLES.iter().filter(|t| present.contains(&t.file)) {
            (t.close_map)(&src.join(t.file))?;
        }
    }

    let marker = dst.join(MIGRATING_FILE);
    write_synced(&marker, b"")?;
    sync_dir(&marker).map_err(io_error)?;

    let mut tables = Vec::with_capacity(TABLES.len());
    for t in &TABLES {
        let records = if present.contains(&t.file) {
            let copy = match to {
                Layout::Segments => t.to_segments,
                Layout::Map => t.to_map,
            };
            Some(copy(&src.join(t.file), &dst.join(t.file))?)
        } else {
            None
        };
        tables.push(TableReport {
            file: t.file,
            records,
        });
    }
    let report = Report {
        src: src.to_path_buf(),
        dst: dst.to_path_buf(),
        to,
        folded,
        tables,
    };

    let record = dst.join(MIGRATION_FILE);
    sync_dir(&record).map_err(io_error)?;
    write_synced(&record, migration_json(&report).as_bytes())?;
    sync_dir(&record).map_err(io_error)?;
    fs::remove_file(&marker).map_err(io_error)?;
    sync_dir(&marker).map_err(io_error)?;
    Ok(report)
}

/// Refuse a `dst` that is `src` or lies inside it, before anything is made
/// there. `src` exists (its lock is held); `dst`'s nearest existing
/// ancestor is resolved, so `..` and links cannot hide the overlap. A
/// `..` below a directory that does not exist yet is taken lexically.
fn refuse_nested(src: &Path, dst: &Path) -> Result<(), StoreError> {
    let src = fs::canonicalize(src).map_err(io_error)?;
    let mut probe = lexical(&std::env::current_dir().map_err(io_error)?.join(dst));
    let mut rest = Vec::new();
    let resolved = loop {
        match fs::canonicalize(&probe) {
            Ok(path) => break path,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let Some(name) = probe.file_name().map(ToOwned::to_owned) else {
                    return Err(io_error(e));
                };
                rest.push(name);
                probe.pop();
            }
            Err(e) => return Err(io_error(e)),
        }
    };
    let dst = rest.iter().rev().fold(resolved, |p, n| p.join(n));
    if dst.starts_with(&src) {
        return Err(StoreError::MigrationRefused(format!(
            "{} is inside the source {}",
            dst.display(),
            src.display()
        )));
    }
    Ok(())
}

/// `path` with `.` and `..` removed by name, for a path whose tail may not
/// exist yet.
fn lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Refuse `dst` when it exists and holds anything but its own `lock`.
fn refuse_non_empty(dst: &Path) -> Result<(), StoreError> {
    let entries = match fs::read_dir(dst) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_error(e)),
    };
    for entry in entries {
        let name = entry.map_err(io_error)?.file_name();
        if name != LOCK_FILE {
            return Err(StoreError::MigrationRefused(format!(
                "{} is not empty: {} exists",
                dst.display(),
                dst.join(name).display()
            )));
        }
    }
    Ok(())
}

/// The tables `src` holds. Every other name must be the lock, an earlier
/// run's record, the `tokens/` directory, a retired v1 file, or a companion file of a table
/// (`<table>.<suffix>`). For `migrate`, the v1 file and its companions are
/// accepted too, the fold's inputs, but only while the v1 main file exists:
/// stray companions are refused. Runs before the fold writes anything.
fn classify(src: &Path, to: Layout) -> Result<Vec<&'static str>, StoreError> {
    let foldable = to == Layout::Segments && src.join(LEGACY_ASSIGNMENTS_FILE).is_file();
    let mut present = Vec::new();
    for entry in fs::read_dir(src).map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        // A real directory only: a file or a symlink by that name is not it.
        if entry.file_name() == TOKENS_DIR && entry.file_type().map_err(io_error)?.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if foldable && is_legacy(&name) {
            continue;
        }
        if name == LEGACY_ASSIGNMENTS_FILE {
            return Err(StoreError::MigrationRefused(format!(
                "{} holds the v1 {LEGACY_ASSIGNMENTS_FILE}, which only \
                 `rusty_orch store migrate` folds and retires (#1354 slice 1)",
                src.display()
            )));
        }
        if name == LOCK_FILE || name == MIGRATION_FILE || fold::is_retired(&name) {
            continue;
        }
        if let Some(t) = TABLES.iter().find(|t| t.file == name) {
            present.push(t.file);
            continue;
        }
        let companion = TABLES.iter().any(|t| {
            name.strip_prefix(t.file)
                .is_some_and(|rest| rest.starts_with('.'))
        });
        if !companion {
            return Err(StoreError::MigrationRefused(format!(
                "{} holds {name}, which is not a table this build knows",
                src.display()
            )));
        }
    }
    Ok(present)
}

/// Whether `name` is the v1 file or one of its unretired companions.
fn is_legacy(name: &str) -> bool {
    name == LEGACY_ASSIGNMENTS_FILE
        || name
            .strip_prefix(LEGACY_ASSIGNMENTS_FILE)
            .is_some_and(|rest| rest.starts_with('.') && !fold::is_retired(name))
}

/// Create `path`, write `bytes` and sync the file.
fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let mut file = fs::File::create(path).map_err(io_error)?;
    file.write_all(bytes).map_err(io_error)?;
    file.sync_all().map_err(io_error)
}

fn io_error(e: io::Error) -> StoreError {
    StoreError::Engine(DurabilityError::Io(e))
}

/// `report` as the JSON of `migration.json`: source, layout, the crate's
/// version and each copied table's record count.
fn migration_json(report: &Report) -> String {
    let tables: Vec<String> = report
        .tables
        .iter()
        .filter_map(|t| t.records.map(|n| format!("{}: {n}", json_string(t.file))))
        .collect();
    let folded = report.folded.as_ref().map_or_else(String::new, |f| {
        format!(
            ", \"folded\": {{\"copied\": {}, \"retired_as\": {}}}",
            f.copied,
            json_string(&f.retired_as)
        )
    });
    format!(
        "{{\"source\": {}, \"layout\": \"{}\", \"version\": \"{}\", \"tables\": {{{}}}{folded}}}\n",
        json_string(&report.src.to_string_lossy()),
        report.to.name(),
        env!("CARGO_PKG_VERSION"),
        tables.join(", ")
    )
}

/// Today's UTC date, for the retired legacy file's name.
fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    fold::utc_date(secs)
}

/// `s` as a JSON string literal.
fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests;

/// A map-layout store in `root/map`, made the way an operator gets one:
/// `fill` writes a segment store in `root/map-src`, which is copied by
/// [`to_map`]. Map-layout stores can no longer be written through `Store`.
#[cfg(test)]
pub(crate) fn map_dir(root: &Path, fill: impl FnOnce(&mut crate::Store)) -> PathBuf {
    let seg = root.join("map-src");
    let mut store = crate::Store::open(&seg).expect("open");
    fill(&mut store);
    drop(store);
    let map = root.join("map");
    to_map(&seg, &map).expect("to map");
    map
}
