//! The WinFsp side: serve the store until Enter, then say what could not be saved.

use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use rusty_fuse_vmd::VmdFs;
use rusty_fuse_winfsp::{mount_ro, mount_rw, Mount};
use rusty_vmd::{Ts, Vmd};
use rusty_vmd_sqlite::SqliteStore;

use super::drafts::{self, Earlier};
use super::{about, adr};
use crate::cli::Adr;

/// Serves `store` without taking edits.
pub fn read_only(
    store: SqliteStore,
    db: &Path,
    point: &str,
    adrs: Option<&Adr<'_>>,
) -> Result<(), String> {
    let fs = Arc::new(VmdFs::new(Vmd::new(store, adr::reports(db, adrs)?)));
    let sync = adr::start(&fs, adrs, now)?;
    let mounted = mount_ro(fs.clone(), point).map_err(|e| e.to_string())?;
    about();
    println!("mounted read-only on {point}; press Enter to unmount");
    let waited = wait(&mounted);
    drop(mounted);
    drop(sync);
    report_left_out(fs.unnameable(), fs.failures());
    waited
}

/// Serves the store at `db`, saving each edit as a new revision.
pub fn writable(
    db: &Path,
    point: &str,
    recovery: &Path,
    replay: bool,
    adrs: Option<&Adr<'_>>,
) -> Result<(), String> {
    std::fs::create_dir_all(recovery).map_err(|e| format!("{}: {e}", recovery.display()))?;
    let fs = Arc::new(drafts::writable(
        db,
        recovery,
        adr::reports(db, adrs)?,
        now,
    )?);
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
        Earlier::Replayed(n) => println!(
            "replayed {n} draft journal(s) before mounting; what that saved stays even if the \
             mount fails. Any not saved under its own name is listed at the end; an emptied \
             file that was never finished is dropped"
        ),
        Earlier::Held(n) => println!(
            "not replayed: {n} unsaved draft(s) from an earlier mount are kept in {}. If this \
             is the store they were typed into, unmount and add --replay-drafts",
            journal.display()
        ),
    }
    let serve = || {
        let _sync = adr::start(&fs, adrs, now)?;
        let mounted = mount_rw(fs.clone(), point).map_err(|e| e.to_string())?;
        about();
        println!("mounted WRITABLE on {point}; press Enter to unmount");
        wait(&mounted)
    };
    let ended = drafts::session(&fs, serve, |line| println!("{line}"));
    report_left_out(fs.unnameable(), fs.failures());
    ended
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
