//! The record of a mount not yet known to have unmounted cleanly. While it
//! exists no window starts another, and only a clean exit or the operator
//! removes it.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub struct Marker(PathBuf);

impl Marker {
    /// The marker kept beside the settings in `file`.
    pub fn beside(file: &Path) -> Self {
        Self(file.with_file_name("unconfirmed"))
    }

    /// The drive of the unresolved mount, if any. A record that cannot be read
    /// counts as unresolved.
    pub fn read(&self) -> Option<String> {
        match std::fs::read_to_string(&self.0) {
            Ok(drive) => Some(drive),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(_) => Some("?".to_owned()),
        }
    }

    /// Records a mount on `drive` before it starts. Fails if one is unresolved.
    pub fn claim(&self, drive: char) -> io::Result<()> {
        if let Some(folder) = self.0.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut new = std::fs::File::options();
        let mut file = new.write(true).create_new(true).open(&self.0)?;
        write!(file, "{drive}")?;
        file.sync_all()
    }

    pub fn clear(&self) -> io::Result<()> {
        match std::fs::remove_file(&self.0) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}
