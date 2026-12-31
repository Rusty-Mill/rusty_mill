//! The record of a mount not yet known to have unmounted cleanly. While it
//! exists no window starts another.
//!
//! An OS lock on a second file is held for as long as an attempt is live, so a
//! live mount is told from an abandoned record, and every change to the record
//! happens under that lock. Each record names its attempt, so a window can only
//! dismiss the one it showed.

use std::fs::{File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Marker(PathBuf);

/// A mount this window owns. Dropped unconfirmed, its record stays.
pub struct Attempt {
    record: PathBuf,
    mine: String,
    lock: File,
}

/// Why nothing may be mounted or dismissed.
#[derive(Debug)]
pub enum Refused {
    /// Another window's mount is still live.
    Live,
    /// An earlier record still stands.
    Unresolved(String),
    Io(io::Error),
}

impl From<io::Error> for Refused {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// The drive a record is about.
pub fn drive(record: &str) -> &str {
    record.split(' ').next().unwrap_or(record)
}

/// Unique across windows and across restarts.
fn identity() -> String {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let nanos = since.map_or(0, |d| d.as_nanos());
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    format!("{}-{count}-{nanos}", std::process::id())
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// A record that cannot be read counts as one.
fn read(path: &Path) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(record) => Some(record),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(_) => Some("?".to_owned()),
    }
}

impl Marker {
    /// The marker kept beside the settings in `file`.
    pub fn beside(file: &Path) -> Self {
        Self(file.with_file_name("unconfirmed"))
    }

    /// Takes the lock every change to the record is made under.
    fn lock(&self) -> Result<File, Refused> {
        if let Some(folder) = self.0.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut options = File::options();
        options.write(true).create(true).truncate(false);
        let file = options.open(self.0.with_extension("lock"))?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(Refused::Live),
            Err(TryLockError::Error(e)) => Err(Refused::Io(e)),
        }
    }

    /// The record left by a mount no window owns any more. `Err(Live)` while
    /// one does.
    pub fn abandoned(&self) -> Result<Option<String>, Refused> {
        let lock = self.lock()?;
        let record = read(&self.0);
        lock.unlock()?;
        Ok(record)
    }

    /// Records a mount on `drive` before it starts.
    pub fn claim(&self, drive: char) -> Result<Attempt, Refused> {
        let lock = self.lock()?;
        if let Some(standing) = read(&self.0) {
            lock.unlock()?;
            return Err(Refused::Unresolved(standing));
        }
        let mine = format!("{drive} {}", identity());
        let mut new = File::options();
        let mut file = new.write(true).create_new(true).open(&self.0)?;
        let attempt = Attempt {
            record: self.0.clone(),
            mine,
            lock,
        };
        file.write_all(attempt.mine.as_bytes())?;
        file.sync_all()?;
        Ok(attempt)
    }

    /// The operator's word that the mount recorded as `seen` is gone. Another
    /// record is left standing and returned.
    pub fn dismiss(&self, seen: &str) -> Result<(), Refused> {
        let lock = self.lock()?;
        let outcome = match read(&self.0) {
            Some(standing) if standing != seen => Err(Refused::Unresolved(standing)),
            _ => remove(&self.0).map_err(Refused::Io),
        };
        lock.unlock()?;
        outcome
    }
}

impl Attempt {
    /// The mount is confirmed gone, or never started: removes its record.
    pub fn confirm(self) -> io::Result<()> {
        match read(&self.record) {
            Some(standing) if standing == self.mine => remove(&self.record),
            _ => Ok(()),
        }
    }
}

impl Drop for Attempt {
    fn drop(&mut self) {
        // Closing the file releases it too, only not necessarily at once.
        if let Err(e) = self.lock.unlock() {
            eprintln!("rusty_wiki: releasing the mount lock: {e}");
        }
    }
}
