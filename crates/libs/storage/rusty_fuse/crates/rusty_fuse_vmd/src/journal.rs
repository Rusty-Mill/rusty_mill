//! A journal of unsaved drafts, so a mount that is killed keeps what was typed.
//!
//! One file per dirty draft, in a directory the caller names (never a database,
//! D-ruling: two database files only). It starts with the draft's path, base and
//! content, then appends each write and truncation. Normal exits delete it (a
//! [`Journal`] removes its file when dropped); a killed process leaves it, and
//! the next mount replays it through the ordinary compare-and-set save. A file
//! that is locked belongs to a live mount and is never touched.
//!
//! Records are appended with one `write` each and not synced: they survive the
//! process being killed, not necessarily the machine losing power.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use rusty_vmd::RevId;

const MAGIC: &[u8; 8] = b"VMDJRN01";
const EXT: &str = "draft";
/// Content longer than this is not a journal's; matches the draft cap.
const MAX: usize = 64 * 1024 * 1024;

const STATE: u8 = 1;
const WRITE: u8 = 2;
const LEN: u8 = 3;
const TOO_LARGE: u8 = 4;

/// What a journal says a draft was when the process ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Replayed {
    pub(crate) path: String,
    pub(crate) base: Option<RevId>,
    pub(crate) body: Vec<u8>,
    /// A write was refused for size, so `body` is not what the program wrote.
    pub(crate) too_large: bool,
}

/// An open journal of one draft.
pub(crate) struct Journal {
    file: Option<File>,
    path: PathBuf,
    /// Set after a failed append: the journal is no longer complete.
    broken: bool,
    /// Leave the file for the next mount, as the content is nowhere else.
    keep: bool,
}

fn state(path: &str, base: Option<RevId>) -> Vec<u8> {
    let mut rec = vec![STATE];
    rec.extend((path.len() as u32).to_le_bytes());
    rec.extend(path.as_bytes());
    rec.push(u8::from(base.is_some()));
    rec.extend(base.map_or(0, |b| b.0).to_le_bytes());
    rec
}

fn blob(tag: u8, a: u64, data: &[u8]) -> Vec<u8> {
    let mut rec = vec![tag];
    rec.extend(a.to_le_bytes());
    rec.extend((data.len() as u32).to_le_bytes());
    rec.extend(data);
    rec
}

impl Journal {
    /// Starts a journal in `dir` for a draft with `body` now.
    pub(crate) fn create(
        dir: &Path,
        name: &str,
        path: &str,
        base: Option<RevId>,
        body: &[u8],
    ) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let target = dir.join(format!("{name}.{EXT}"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        file.try_lock().map_err(io::Error::other)?;
        let mut head = MAGIC.to_vec();
        head.extend(state(path, base));
        head.extend(blob(WRITE, 0, body));
        file.write_all(&head)?;
        Ok(Self {
            file: Some(file),
            path: target,
            broken: false,
            keep: false,
        })
    }

    fn append(&mut self, rec: &[u8]) -> io::Result<()> {
        let Some(file) = self.file.as_mut().filter(|_| !self.broken) else {
            return Ok(());
        };
        file.write_all(rec).inspect_err(|_| self.broken = true)
    }

    pub(crate) fn wrote(&mut self, offset: u64, data: &[u8]) -> io::Result<()> {
        self.append(&blob(WRITE, offset, data))
    }

    pub(crate) fn truncated(&mut self, len: u64) -> io::Result<()> {
        self.append(&blob(LEN, len, &[]))
    }

    pub(crate) fn too_large(&mut self) -> io::Result<()> {
        self.append(&blob(TOO_LARGE, 0, &[]))
    }

    /// The draft's path or base changed.
    pub(crate) fn moved(&mut self, path: &str, base: Option<RevId>) -> io::Result<()> {
        self.append(&state(path, base))
    }

    /// Leaves the file for the next mount to replay.
    pub(crate) fn keep(&mut self) {
        self.keep = true;
    }

    /// Deletes the file when dropped, though it was kept: its content is saved.
    pub(crate) fn release(&mut self) {
        self.keep = false;
    }
}

impl Drop for Journal {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        // Removed while still open and locked, so no other mount can take it between.
        if let Err(e) = fs::remove_file(&self.path) {
            eprintln!(
                "rusty_fuse_vmd: journal {} not removed: {e}",
                self.path.display()
            );
        }
        self.file = None;
    }
}

/// Reads one journal's bytes into what the draft was. `None` if it is not a
/// journal or never got as far as a first state. A record cut short by the kill
/// is ignored.
fn parse(bytes: &[u8]) -> Option<Replayed> {
    let mut at = bytes.strip_prefix(MAGIC.as_slice())?;
    let mut out: Option<Replayed> = None;
    while let Some((&tag, rest)) = at.split_first() {
        let Some((used, next)) = record(tag, rest, &mut out) else {
            break;
        };
        at = &rest[used..];
        if !next {
            break;
        }
    }
    out
}

fn take<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at + N)?.try_into().ok()
}

/// Applies one record; the bytes it used and whether to go on.
fn record(tag: u8, b: &[u8], out: &mut Option<Replayed>) -> Option<(usize, bool)> {
    if tag == STATE {
        let n = u32::from_le_bytes(take(b, 0)?) as usize;
        let path = String::from_utf8(b.get(4..4 + n)?.to_vec()).ok()?;
        let has = *b.get(4 + n)? != 0;
        let base = u64::from_le_bytes(take(b, 5 + n)?);
        let (body, too_large) = out
            .take()
            .map_or((Vec::new(), false), |r| (r.body, r.too_large));
        *out = Some(Replayed {
            path,
            base: has.then_some(RevId(base)),
            body,
            too_large,
        });
        return Some((13 + n, true));
    }
    let a = u64::from_le_bytes(take(b, 0)?);
    let n = u32::from_le_bytes(take(b, 8)?) as usize;
    let data = b.get(12..12 + n)?;
    let r = out.as_mut()?;
    match tag {
        WRITE => {
            let end = usize::try_from(a)
                .ok()?
                .checked_add(n)
                .filter(|e| *e <= MAX)?;
            if r.body.len() < end {
                r.body.resize(end, 0);
            }
            r.body[end - n..end].copy_from_slice(data);
        }
        LEN => {
            let len = usize::try_from(a).ok().filter(|l| *l <= MAX)?;
            r.body.resize(len, 0);
            r.too_large &= len != 0;
        }
        TOO_LARGE => r.too_large = true,
        _ => return None,
    }
    Some((12 + n, true))
}

/// Locks and reads one journal file; `None` if a live mount holds it or there
/// is nothing to replay.
fn open_one(path: PathBuf) -> io::Result<Option<Found>> {
    let mut file = OpenOptions::new().read(true).write(true).open(&path)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(e)) => return Err(e),
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let mut journal = Journal {
        file: Some(file),
        path,
        broken: true,
        keep: false,
    };
    match parse(&bytes) {
        Some(replayed) => Ok(Some(Found { replayed, journal })),
        // Ours but killed before its first record: nothing to replay.
        None if bytes.starts_with(MAGIC) => Ok(None),
        // Not ours: left as it is.
        None => {
            journal.keep();
            Ok(None)
        }
    }
}

/// A journal found on disk and held (locked) until it is dealt with.
pub(crate) struct Found {
    pub(crate) replayed: Replayed,
    pub(crate) journal: Journal,
}

/// The journals in `dir` that no live mount holds, oldest name first. A file
/// that is not a journal is left alone; one that is empty of drafts is removed.
pub(crate) fn find(dir: &Path) -> io::Result<Vec<Found>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == EXT))
        .collect();
    paths.sort();
    let mut found = Vec::new();
    // One bad entry never ends the scan: the journals already held would be
    // dropped, which deletes them before their drafts are saved.
    for path in paths {
        match open_one(path.clone()) {
            Ok(Some(one)) => found.push(one),
            Ok(None) => {}
            Err(e) => eprintln!("rusty_fuse_vmd: journal {} skipped: {e}", path.display()),
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    #[test]
    fn writes_truncations_and_moves_replay_in_order() {
        let d = dir();
        let mut j = Journal::create(d.path(), "a", "n/a.md", Some(RevId(3)), b"hello").unwrap();
        j.wrote(5, b" world").unwrap();
        j.wrote(0, b"J").unwrap();
        j.moved("n/b.md", Some(RevId(4))).unwrap();
        j.truncated(4).unwrap();
        j.keep();
        drop(j);
        let found = find(d.path()).unwrap();
        assert_eq!(found.len(), 1);
        let r = &found[0].replayed;
        assert_eq!(
            (r.path.as_str(), r.base, r.body.as_slice(), r.too_large),
            ("n/b.md", Some(RevId(4)), b"Jell".as_slice(), false)
        );
    }

    #[test]
    fn a_record_cut_short_by_the_kill_is_ignored() {
        let d = dir();
        let mut j = Journal::create(d.path(), "a", "a.md", None, b"abc").unwrap();
        j.keep();
        let target = d.path().join("a.draft");
        drop(j);
        let mut f = OpenOptions::new().append(true).open(&target).unwrap();
        f.write_all(&blob(WRITE, 3, b"defgh")[..9]).unwrap();
        let found = find(d.path()).unwrap();
        assert_eq!(found[0].replayed.body, b"abc");
        assert_eq!(found[0].replayed.base, None);
    }

    #[test]
    fn a_dropped_journal_leaves_no_file_and_a_live_one_is_not_found() {
        let d = dir();
        let live = Journal::create(d.path(), "live", "a.md", None, b"x").unwrap();
        assert!(find(d.path()).unwrap().is_empty(), "locked by its owner");
        drop(live);
        assert!(find(d.path()).unwrap().is_empty());
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn foreign_and_empty_files_replay_nothing() {
        let d = dir();
        fs::write(d.path().join("x.draft"), b"not a journal").unwrap();
        fs::write(d.path().join("y.draft"), MAGIC).unwrap();
        assert!(find(d.path()).unwrap().is_empty());
        assert!(d.path().join("x.draft").exists(), "a foreign file stays");
        assert!(!d.path().join("y.draft").exists(), "an empty journal goes");
    }

    #[test]
    fn a_refused_size_is_remembered_until_the_file_is_truncated_to_start_over() {
        let d = dir();
        let mut j = Journal::create(d.path(), "a", "a.md", Some(RevId(1)), b"a").unwrap();
        j.too_large().unwrap();
        j.keep();
        drop(j);
        assert!(find(d.path()).unwrap()[0].replayed.too_large);
    }
}
