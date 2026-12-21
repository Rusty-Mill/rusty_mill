//! The offline move of a projects file to version 3 (card #1873), and its undo.
//!
//! Starting the board never migrates: an older file loads as it always did, every repository's
//! implicit project becoming an ordinary project, with no card or file written. The move
//! (folding a repository project that doubles another project, re-pointing its cards, saving
//! version 3) is a separate step an operator takes with the board stopped. Because the old binary
//! cannot read version 3, and the card re-pointing lives in the card store, [`run`] first takes
//! a matched pair of snapshots (`projects.json.pre-v3` and `<db>.pre-v3`, the database
//! checkpointed so the main file is the whole of it) and refuses to run if either exists.
//! [`restore`] puts the pair back, so the previous binary opens exactly what it left.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::board::{Board, Roles};
use crate::projects::Projects;
use crate::settings::migration_sink;
use crate::sqlite::SqliteStore;

/// What [`run`] did.
#[derive(Debug, Serialize)]
pub struct Report {
    /// `(repository project, project it folded into)`.
    pub folds: Vec<(String, String)>,
    /// Cards re-pointed from a folded project.
    pub cards_moved: usize,
    /// The copy of the projects file made first.
    pub projects_snapshot: PathBuf,
    /// The copy of the card database made first.
    pub db_snapshot: PathBuf,
}

/// `path` with `.pre-v3` appended to its file name.
pub fn snapshot_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".pre-v3");
    PathBuf::from(name)
}

/// Migrate `projects_file` and the cards in `db`; `Ok(None)` when the file is already version 3.
/// The board must not be running.
///
/// # Errors
/// If either snapshot already exists (restore it, or remove it, first), or a file or the store
/// cannot be read or written. After a failure past the snapshots, [`restore`] returns both
/// files to how they were.
pub fn run(projects_file: &Path, db: &Path) -> Result<Option<Report>, String> {
    let (migrated, folds) = Projects::load_migrating(projects_file)?;
    let Some(folds) = folds else {
        return Ok(None);
    };
    let (projects_snapshot, db_snapshot) = (snapshot_of(projects_file), snapshot_of(db));
    if let Some(taken) = [&projects_snapshot, &db_snapshot]
        .iter()
        .find(|p| p.exists())
    {
        return Err(format!(
            "{} exists: restore the pair (--restore-projects-snapshot) or remove it first",
            taken.display()
        ));
    }
    let store = SqliteStore::open(db).map_err(|e| format!("--db {}: {e}", db.display()))?;
    store.checkpoint().map_err(|e| e.to_string())?;
    std::fs::copy(db, &db_snapshot).map_err(|e| format!("{}: {e}", db_snapshot.display()))?;
    std::fs::copy(projects_file, &projects_snapshot)
        .map_err(|e| format!("{}: {e}", projects_snapshot.display()))?;
    let board = Board::new(store, Roles::default())
        .with_projects(migrated)
        .with_projects_sink(migration_sink(projects_file.to_path_buf()));
    let cards_moved = board
        .finish_projects_migration(&folds)
        .map_err(|e| format!("{e}; restore the snapshots to undo"))?;
    Ok(Some(Report {
        folds,
        cards_moved,
        projects_snapshot,
        db_snapshot,
    }))
}

/// Put the snapshots [`run`] took back over the projects file and the card database, and remove
/// them. The board must not be running.
///
/// # Errors
/// If a snapshot is missing (nothing is changed then) or a copy fails.
pub fn restore(projects_file: &Path, db: &Path) -> Result<(), String> {
    let (projects_snapshot, db_snapshot) = (snapshot_of(projects_file), snapshot_of(db));
    if let Some(gone) = [&projects_snapshot, &db_snapshot]
        .iter()
        .find(|p| !p.exists())
    {
        return Err(format!("{} is missing: nothing restored", gone.display()));
    }
    // Writes made after the snapshot may still sit in the log; they belong to the migrated state.
    for suffix in ["-wal", "-shm"] {
        let mut log = db.as_os_str().to_owned();
        log.push(suffix);
        match std::fs::remove_file(PathBuf::from(&log)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", PathBuf::from(&log).display())),
        }
    }
    std::fs::copy(&db_snapshot, db).map_err(|e| format!("{}: {e}", db.display()))?;
    std::fs::copy(&projects_snapshot, projects_file)
        .map_err(|e| format!("{}: {e}", projects_file.display()))?;
    for snapshot in [projects_snapshot, db_snapshot] {
        std::fs::remove_file(&snapshot).map_err(|e| format!("{}: {e}", snapshot.display()))?;
    }
    Ok(())
}
