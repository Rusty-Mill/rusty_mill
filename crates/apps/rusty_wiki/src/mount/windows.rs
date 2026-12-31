//! The WinFsp side: serve the store until Enter, then say what could not be saved.

use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use rusty_fuse_vmd::{Kept, VmdFs};
use rusty_fuse_winfsp::{mount_ro, mount_rw, Mount};
use rusty_vmd::{MemStore, Ts, Vmd};
use rusty_vmd_sqlite::SqliteStore;

use super::drafts::{self, Earlier};
use super::{about, outcome};

/// Serves `store` without taking edits.
pub fn read_only(store: SqliteStore, point: &str) -> Result<(), String> {
    let fs = Arc::new(VmdFs::new(Vmd::new(store, MemStore::new())));
    let mounted = mount_ro(fs.clone(), point).map_err(|e| e.to_string())?;
    about();
    println!("mounted read-only on {point}; press Enter to unmount");
    let waited = wait(&mounted);
    drop(mounted);
    report_left_out(fs.unnameable(), fs.failures());
    waited
}

/// Serves the store at `db`, saving each edit as a new revision.
pub fn writable(db: &Path, point: &str, recovery: &Path, replay: bool) -> Result<(), String> {
    std::fs::create_dir_all(recovery).map_err(|e| format!("{}: {e}", recovery.display()))?;
    let fs = Arc::new(drafts::writable(db, recovery, now)?);
    let journal = drafts::folder(db, recovery)?;
    let elsewhere = drafts::left_elsewhere(recovery, &journal);
    if elsewhere > 0 {
        println!(
            "not replayed: {elsewhere} unsaved draft(s) of another store, or of this one \
             before it moved, are kept under {}",
            rusty_fuse_vmd::journal_beside(recovery).display()
        );
    }
    match drafts::earlier(&fs, &journal, replay)? {
        Earlier::Replayed(0) | Earlier::Held(0) => {}
        Earlier::Replayed(n) => println!("saved {n} unsaved draft(s) left by an earlier mount"),
        Earlier::Held(n) => println!(
            "not replayed: {n} unsaved draft(s) from an earlier mount are kept in {}. If this \
             is the store they were typed into, unmount and add --replay-drafts",
            journal.display()
        ),
    }
    let mounted = mount_rw(fs.clone(), point).map_err(|e| e.to_string())?;
    about();
    println!("mounted WRITABLE on {point}; press Enter to unmount");
    let waited = wait(&mounted);
    drop(mounted);
    fs.save_leftovers();
    report_left_out(fs.unnameable(), fs.failures());
    let mut lost = Vec::new();
    for rejected in fs.rejected() {
        let path = rejected.path;
        match rejected.kept {
            Kept::Copy(copy) => println!("conflict: {path:?} was also saved as {copy:?}"),
            Kept::File(file) => println!("not stored: {path:?} is in {}", file.display()),
            Kept::Memory(_) => {
                println!("LOST: {path:?} could not be written anywhere");
                lost.push(path);
            }
        }
    }
    outcome(waited, &lost)
}

/// Waits for Enter, then names what Windows could not list.
fn wait(mounted: &Mount) -> Result<(), String> {
    let waited = std::io::stdin().read_line(&mut String::new());
    for entry in mounted.skipped() {
        let name = String::from_utf8_lossy(&entry.name);
        println!("left out (Windows cannot name it): {name:?}");
    }
    waited.map(drop).map_err(|e| format!("stdin: {e}"))
}

fn report_left_out(unnameable: Vec<String>, failures: Vec<(String, rusty_vmd::Error)>) {
    for path in unnameable {
        println!("left out (name too long): {path:?}");
    }
    for (path, error) in failures {
        println!("failed: {path:?}: {error}");
    }
}

/// Milliseconds since the Unix epoch.
fn now() -> Ts {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
