//! Retire the v1 `assignments.mmap` (#1354 slice 1, D334 E2, plan §3.1):
//! copy each goal's v1 record that has no v2 record into
//! `assignments-v2.mmap`, check that every goal's factory reads the same
//! before and after, and rename the v1 file and its companions to
//! `assignments.mmap.retired-<date>`. Nothing is deleted.
//!
//! It runs only inside `rusty_orch store migrate`'s preflight, under the
//! source directory's lock. A crash before the rename leaves the v1 file in
//! place with its records already in v2, which reads the same; the next run
//! copies nothing and renames it. The main file is renamed before its
//! companions, so a crash in between leaves stray companions, which
//! `migrate` then refuses by name, and no v1 store is opened without its
//! companions.

use std::fs;
use std::path::Path;

use orch_core::factory::Factory;
use rusty_multimodal_db_engine::durability::{sync_parent_dir, DurabilityError};
use rusty_multimodal_db_engine::generic::query::{AllIds, GetById};
use rusty_multimodal_db_engine::generic::GenericMmapStore;

use crate::assignments::{AssignmentRecord, LegacyAssignmentRecord};
use crate::record::{ById, Revision};
use crate::{engine_error, StoreError, ASSIGNMENTS_FILE, LEGACY_ASSIGNMENTS_FILE};

type V2 = GenericMmapStore<AssignmentRecord, ById, Revision>;
type V1 = GenericMmapStore<LegacyAssignmentRecord, ById, Revision>;

/// The infix of a retired v1 file's name: `assignments.mmap.retired-<date>`.
pub(crate) const RETIRED: &str = ".retired-";

/// What a fold did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folded {
    /// v1 records copied into v2: those whose goal had no v2 record.
    pub copied: u64,
    /// The name the v1 file now has.
    pub retired_as: String,
}

/// Fold and retire the v1 file in `dir`, if there is one; `retired` is the
/// date in its new name. The caller holds `dir`'s lock.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a record does not rebuild or a factory
/// would read differently after the fold (then nothing is renamed);
/// [`StoreError::MigrationRefused`] when the retired name is taken;
/// [`StoreError::Engine`] when a read, write or rename fails.
pub(crate) fn fold_legacy(dir: &Path, retired: &str) -> Result<Option<Folded>, StoreError> {
    let v1_path = dir.join(LEGACY_ASSIGNMENTS_FILE);
    if !v1_path.is_file() {
        return Ok(None);
    }
    let retired_as = format!("{LEGACY_ASSIGNMENTS_FILE}{RETIRED}{retired}");
    if dir.join(&retired_as).exists() {
        return Err(StoreError::MigrationRefused(format!(
            "cannot retire {}: {retired_as} already exists",
            v1_path.display()
        )));
    }
    let v1 = V1::open_portable(&v1_path)?;
    let v2_path = dir.join(ASSIGNMENTS_FILE);
    let mut v2 = if v2_path.exists() {
        V2::open_portable(&v2_path)?
    } else {
        V2::create(Vec::new(), &v2_path)?
    };
    let mut ids = v1.all_ids();
    ids.extend(v2.all_ids());
    ids.sort_unstable();
    ids.dedup();

    let before = factories(&v2, Some(&v1), &ids)?;
    let mut copied = 0;
    for id in v1.all_ids() {
        if v2.get(id).is_some() {
            continue;
        }
        if let Some(record) = v1.get(id) {
            v2.insert(AssignmentRecord::from(record))
                .map_err(|e| StoreError::Engine(engine_error(e)))?;
            copied += 1;
        }
    }
    if factories(&v2, None, &ids)? != before {
        return Err(StoreError::Corrupt(
            "folding the v1 assignments would change a goal's factory".to_owned(),
        ));
    }
    drop(v1);
    drop(v2);
    retire(dir, &retired_as)?;
    Ok(Some(Folded { copied, retired_as }))
}

/// Every goal's factory, read the way [`crate::Store::load_factory`] does.
fn factories(v2: &V2, v1: Option<&V1>, ids: &[i64]) -> Result<Vec<Option<Factory>>, StoreError> {
    ids.iter()
        .map(|&id| {
            assignment_record_in(v2, v1, id)
                .map(AssignmentRecord::into_factory)
                .transpose()
        })
        .collect()
}

/// The v2 record under `key`, or its v1 record read as unleased: the map
/// layout's read-through rule, which `Store` dropped in slice 3.
fn assignment_record_in(v2: &V2, v1: Option<&V1>, key: i64) -> Option<AssignmentRecord> {
    v2.get(key)
        .or_else(|| v1.and_then(|v1| v1.get(key)).map(AssignmentRecord::from))
}

/// Rename `assignments.mmap` to `retired_as`, then each companion
/// `assignments.mmap.<suffix>` to `<retired_as>.<suffix>`, and sync `dir`.
fn retire(dir: &Path, retired_as: &str) -> Result<(), StoreError> {
    let rename = |from: &str, to: &str| fs::rename(dir.join(from), dir.join(to)).map_err(io_error);
    rename(LEGACY_ASSIGNMENTS_FILE, retired_as)?;
    let prefix = format!("{LEGACY_ASSIGNMENTS_FILE}.");
    for entry in fs::read_dir(dir).map_err(io_error)? {
        let name = entry.map_err(io_error)?.file_name();
        let name = name.to_string_lossy();
        let Some(suffix) = name.strip_prefix(&prefix) else {
            continue;
        };
        if name.starts_with(retired_as) || is_retired(&name) {
            continue;
        }
        rename(&name, &format!("{retired_as}.{suffix}"))?;
    }
    sync_parent_dir(&dir.join(retired_as)).map_err(io_error)
}

/// Whether `name` belongs to a retired v1 file.
pub(crate) fn is_retired(name: &str) -> bool {
    name.strip_prefix(LEGACY_ASSIGNMENTS_FILE)
        .is_some_and(|rest| rest.starts_with(RETIRED))
}

fn io_error(e: std::io::Error) -> StoreError {
    StoreError::Engine(DurabilityError::Io(e))
}

/// `secs` after the Unix epoch as a UTC date, `YYYY-MM-DD` (Hinnant's
/// civil-from-days).
pub(crate) fn utc_date(secs: u64) -> String {
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests;

/// `goal`'s factory in the map-layout store in `dir`, read through v1 the
/// way the map layout did.
#[cfg(test)]
pub(crate) fn map_factory(dir: &Path, goal: orch_core::GoalId) -> Factory {
    let v2 = V2::open_portable(&dir.join(ASSIGNMENTS_FILE)).expect("v2");
    let v1_path = dir.join(LEGACY_ASSIGNMENTS_FILE);
    let v1 = v1_path
        .is_file()
        .then(|| V1::open_portable(&v1_path).expect("v1"));
    assignment_record_in(&v2, v1.as_ref(), crate::record::key(goal))
        .map_or_else(|| Ok(Factory::default()), AssignmentRecord::into_factory)
        .expect("factory")
}
