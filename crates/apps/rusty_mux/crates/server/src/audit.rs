//! C23: the audit log of security-relevant actions (who connected, attached,
//! took over, was granted a lease, was shared a session, was refused by a
//! limit). One JSON object per line in `audit.log` in an owner-only
//! directory, rotated at [`MAX`] bytes into `audit.log.1` ... `.`[`KEEP`].
//! It never holds terminal contents, input or secrets: ids, principals and
//! counts only.

use std::fmt::Display;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// A log's size before it rotates.
pub(crate) const MAX: u64 = 8 << 20;
/// Rotated logs kept beside the current one.
const KEEP: u32 = 4;
const NAME: &str = "audit.log";

#[derive(Debug)]
pub(crate) struct Audit {
    dir: PathBuf,
    out: File,
    size: u64,
    max: u64,
    /// A write failed and was reported; reported again only after one works.
    failed: bool,
}

impl Audit {
    /// Opens the log in `dir`, made owner-only if missing.
    pub(crate) fn open(dir: &Path, max: u64) -> io::Result<Self> {
        let dir = crate::store::make_private_dir(dir)?;
        let (out, size) = append(&dir.join(NAME))?;
        Ok(Self {
            dir,
            out,
            size,
            max,
            failed: false,
        })
    }

    /// Writes one entry: `event` and `fields` at `at_ms` (unix ms). A failed
    /// write is reported on stderr once and never stops the server.
    pub(crate) fn record(&mut self, at_ms: u64, event: &str, fields: &[(&str, &dyn Display)]) {
        let line = line(at_ms, event, fields);
        match self.write(line.as_bytes()) {
            Ok(()) => self.failed = false,
            Err(e) if !self.failed => {
                self.failed = true;
                eprintln!("rusty-mux-server: audit log {}: {e}", self.dir.display());
            }
            Err(_) => {}
        }
    }

    fn write(&mut self, line: &[u8]) -> io::Result<()> {
        if self.size > 0 && self.size + line.len() as u64 > self.max {
            self.rotate()?;
        }
        self.out.write_all(line)?;
        self.size += line.len() as u64;
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        let at = |n: u32| self.dir.join(format!("{NAME}.{n}"));
        let _ = fs::remove_file(at(KEEP));
        for n in (1..KEEP).rev() {
            if at(n).exists() {
                fs::rename(at(n), at(n + 1))?;
            }
        }
        fs::rename(self.dir.join(NAME), at(1))?;
        (self.out, self.size) = append(&self.dir.join(NAME))?;
        Ok(())
    }
}

#[cfg(unix)]
fn append(path: &Path) -> io::Result<(File, u64)> {
    use std::os::unix::fs::OpenOptionsExt;
    let file = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

#[cfg(not(unix))]
fn append(path: &Path) -> io::Result<(File, u64)> {
    let file = OpenOptions::new().append(true).create(true).open(path)?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

/// `{"at":..,"event":"..","k":"v",...}` and a newline; every value a string.
fn line(at_ms: u64, event: &str, fields: &[(&str, &dyn Display)]) -> String {
    let mut out = format!("{{\"at\":{at_ms},\"event\":");
    string(&mut out, event);
    for (key, value) in fields {
        out.push(',');
        string(&mut out, key);
        out.push(':');
        string(&mut out, &value.to_string());
    }
    out.push_str("}\n");
    out
}

fn string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rusty-mux-audit-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn an_entry_is_one_escaped_json_line() {
        let l = line(7, "attach", &[("client", &3), ("name", &"a\"b\nc")]);
        assert_eq!(
            l,
            "{\"at\":7,\"event\":\"attach\",\"client\":\"3\",\"name\":\"a\\\"b\\u000ac\"}\n"
        );
    }

    #[test]
    fn entries_append_and_survive_a_reopen() {
        let dir = scratch("append");
        Audit::open(&dir, MAX).unwrap().record(1, "a", &[]);
        Audit::open(&dir, MAX).unwrap().record(2, "b", &[]);
        let text = fs::read_to_string(dir.join(NAME)).unwrap();
        assert_eq!(text.lines().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_log_rotates_and_keeps_a_few() {
        let dir = scratch("rotate");
        let mut audit = Audit::open(&dir, 100).unwrap();
        for i in 0..40 {
            audit.record(i, "entry", &[("n", &i)]);
        }
        assert!(fs::metadata(dir.join(NAME)).unwrap().len() <= 100);
        assert!(dir.join("audit.log.1").exists());
        assert!(dir.join(format!("audit.log.{KEEP}")).exists());
        assert!(!dir.join(format!("audit.log.{}", KEEP + 1)).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_log_and_its_directory_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("mode");
        Audit::open(&dir, MAX).unwrap().record(1, "a", &[]);
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&dir.join(NAME)), 0o600);
        fs::remove_dir_all(dir).unwrap();
    }
}
