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
/// The log's directory under the state directory. It is not store data: an
/// unreadable store is set aside without it (Windows moves no open file).
pub(crate) const DIR: &str = "audit";

#[derive(Debug)]
pub(crate) struct Audit {
    dir: PathBuf,
    /// The active log; `None` between a rotation that moved it away and the
    /// open of its replacement, which the next record retries.
    out: Option<File>,
    size: u64,
    max: u64,
    /// A write failed and was reported; reported again only after one works.
    failed: bool,
    /// Test only: makes the next open of the active log fail once.
    #[cfg(test)]
    fail_open: bool,
}

impl Audit {
    /// A log in `dir` (made owner-only when first opened), not yet opened.
    pub(crate) fn new(dir: &Path, max: u64) -> Self {
        Self {
            dir: dir.to_owned(),
            out: None,
            size: 0,
            max,
            failed: false,
            #[cfg(test)]
            fail_open: false,
        }
    }

    /// Opens the log now. A failure is returned once and remembered as
    /// reported; the next record tries again.
    pub(crate) fn start(&mut self) -> io::Result<()> {
        let opened = self.reopen();
        self.failed = opened.is_err();
        opened
    }

    #[cfg(test)]
    fn open(dir: &Path, max: u64) -> io::Result<Self> {
        let mut audit = Self::new(dir, max);
        audit.reopen()?;
        Ok(audit)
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
        // A rotation that moved the log but could not open its replacement
        // left no active file: open it now, without rolling again.
        if self.out.is_none() {
            self.reopen()?;
        }
        if self.size > 0 && self.size + line.len() as u64 > self.max {
            self.rotate()?;
        }
        let out = self.out.as_mut().ok_or_else(closed)?;
        out.write_all(line)?;
        self.size += line.len() as u64;
        Ok(())
    }

    /// Moves the generations along, then opens a fresh active log. Once the
    /// active log has moved, a failed open leaves `out` empty, so the next
    /// record only opens the replacement.
    fn rotate(&mut self) -> io::Result<()> {
        let at = |n: u32| self.dir.join(format!("{NAME}.{n}"));
        let _ = fs::remove_file(at(KEEP));
        for n in (1..KEEP).rev() {
            if at(n).exists() {
                fs::rename(at(n), at(n + 1))?;
            }
        }
        fs::rename(self.dir.join(NAME), at(1))?;
        self.out = None;
        self.size = 0;
        self.reopen()
    }

    /// Makes the owner-only directory and opens (or creates) the active log
    /// for appending.
    fn reopen(&mut self) -> io::Result<()> {
        #[cfg(test)]
        if std::mem::take(&mut self.fail_open) {
            return Err(io::Error::other("injected open failure"));
        }
        self.dir = crate::store::make_private_dir(&self.dir)?;
        let (out, size) = append(&self.dir.join(NAME))?;
        self.out = Some(out);
        self.size = size;
        Ok(())
    }
}

fn closed() -> io::Error {
    io::Error::other("the audit log is not open")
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

    /// A replacement that fails to open once is opened by the next record,
    /// with no second roll of the generations and no loss of the old log.
    #[test]
    fn a_failed_replacement_open_recovers_on_the_next_record() {
        let dir = scratch("reopen");
        let mut audit = Audit::open(&dir, 100).unwrap();
        for i in 0..2 {
            audit.record(i, "entry", &[("n", &i)]);
        }
        let before = fs::read_to_string(dir.join(NAME)).unwrap();
        audit.fail_open = true;
        // Fills the log, so this record rotates; the replacement open fails.
        audit.record(9, "big", &[("pad", &"x".repeat(80))]);
        assert_eq!(fs::read_to_string(dir.join("audit.log.1")).unwrap(), before);
        assert!(!dir.join(NAME).exists());
        audit.record(10, "after", &[]);
        let active = fs::read_to_string(dir.join(NAME)).unwrap();
        assert_eq!(active.lines().count(), 1, "{active}");
        assert!(active.contains("after"));
        assert_eq!(fs::read_to_string(dir.join("audit.log.1")).unwrap(), before);
        assert!(!dir.join("audit.log.2").exists(), "rolled only once");
        fs::remove_dir_all(dir).unwrap();
    }

    /// A startup open that fails is retried by later records, reported
    /// once, and still makes the owner-only log.
    #[test]
    fn a_failed_first_open_recovers_on_a_later_record() {
        let dir = scratch("first");
        let mut audit = Audit::new(&dir, MAX);
        audit.fail_open = true;
        assert!(audit.start().is_err());
        assert!(audit.failed, "reported at startup");
        assert!(!dir.exists(), "nothing was made yet");
        audit.fail_open = true;
        audit.record(1, "lost", &[]);
        assert!(audit.failed && !dir.exists(), "still down, not re-reported");
        audit.record(2, "kept", &[("k", &"v")]);
        assert!(!audit.failed, "recovered");
        let text = fs::read_to_string(dir.join(NAME)).unwrap();
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(text.contains("kept") && !text.contains("lost"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir), 0o700);
            assert_eq!(mode(&dir.join(NAME)), 0o600);
        }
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
