//! The pairing file on disk: one writer at a time, and a durable replace.
//!
//! [`Lock`] is `FILE.lock`, made exclusively by the process that edits the
//! file and removed when it is done; `ctl` and the server both take it, so
//! neither commits a snapshot the other has overtaken. [`save`] writes the
//! whole file to a sibling, syncs it, renames it over the file and syncs the
//! directory, so a crash leaves the old file or the new one, whole.
//! [`sync`] makes what a path shows durable (the server runs it before it
//! trusts a file it did not just write).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// The right to edit the pairing file. A lock left by a crash is removed by
/// hand; until then every edit is refused (fail closed), never merged.
#[derive(Debug)]
pub struct Lock(PathBuf);

impl Lock {
    /// Takes the lock of `file`, or says who has it.
    pub fn take(file: &Path) -> Result<Self, String> {
        let mut name = file.as_os_str().to_owned();
        name.push(".lock");
        let path = PathBuf::from(name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        match options.open(&path) {
            Ok(_) => Ok(Self(path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(format!(
                "another pair command is editing {}; if none is running, remove {}",
                file.display(),
                path.display()
            )),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // Nothing to do if it is already gone; a lock that cannot be removed
        // stays and refuses the next edit, which is the safe side.
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Replaces `file` with `text`, mode 0600, durably: sibling, file sync,
/// rename, directory sync. An error at any step leaves what a reader sees
/// either old or new, and the caller must not take it as durable.
pub fn save(file: &Path, text: &str) -> io::Result<()> {
    let mut temp = file.as_os_str().to_owned();
    temp.push(".new");
    let temp = PathBuf::from(temp);
    // A stale sibling (or a link planted there) is removed, and the new one
    // must be created by us, so it has our mode and is no one's link.
    match std::fs::remove_file(&temp) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut f = options.open(&temp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&temp, file)?;
    sync_dir(file)
}

/// Makes the file at `file` and its directory entry durable. A missing file
/// has nothing to sync but its directory.
pub fn sync(file: &Path) -> io::Result<()> {
    match File::open(file) {
        Ok(f) => f.sync_all()?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    sync_dir(file)
}

fn sync_dir(file: &Path) -> io::Result<()> {
    let dir = match file.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    // Windows cannot open a directory to sync it; the rename is its best.
    #[cfg(unix)]
    File::open(dir)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}
