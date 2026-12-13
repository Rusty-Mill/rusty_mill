//! Files-on-disk [`DocStore`] adapter for `rusty_vmd`: a directory of markdown files.
//!
//! The behaviour a plain Forge directory has today, behind the one port.
//!
//! - **No history.** The revision id is derived from the content hash
//!   ([`Rev::derived`]), `at` is the file's mtime, `parent` is `None`, and
//!   `read` with a timestamp is [`Error::Unsupported`].
//! - **Content ETag, not a durable revision.** The revision id is a hash of
//!   the bytes, so after A -> B -> A a token taken at the first A is valid
//!   again: compare-and-set here is "write only if the bytes are unchanged".
//!   A client that needs strict stale-revision protection (a writable mount,
//!   multi-writer sync, merge logic) must use a durable-revision store, not
//!   this one. See `docs/projects/virtualized_markdown/file-adapter-design.md`.
//! - **No symlink is followed.** Reads, directory creation, listing and writes
//!   go through `rusty_confined_fs`. On Linux every path component is opened by
//!   descriptor with `O_NOFOLLOW`, so a symlink at any component, before or
//!   during an operation, is refused (listing skips symlinks). Elsewhere the
//!   confined crate only checks, so a symlink swapped in mid-call is not
//!   stopped. Not covered anywhere: mounts and hard links inside the tree, and
//!   content or listing changes by other accounts. The root is trusted and may
//!   be a symlink; keep the tree owned by the account running the store.
//! - **Best-effort read stability.** A read compares length and full-resolution
//!   mtime before and after and retries; this detects most edits made while
//!   reading but is not a snapshot.
//! - **Atomic publication.** A write is staged in a sibling, synced and renamed
//!   over the target, so a reader sees the old file or the new one.
//! - **File/directory rule.** A write whose path has a file as an ancestor, or
//!   that names an existing directory (even empty), is [`Error::PathConflict`],
//!   the same rule `rusty_vmd::conflicts` states for every adapter.
//! - **Not serialized.** The compare-and-set check and the replace are separate
//!   steps: two writers can both pass the check and both publish, and the last
//!   rename wins. This is a stale-editor guard, not a concurrency guard;
//!   `rusty_vmd`'s single-writer rule applies.
//! - The reserved `reports/` directory and staging files (`.<...>.tmp`, including
//!   leftovers from a crash) are never listed.

use rusty_confined_fs::Kind;
use rusty_vmd::{DocPath, DocStore, Document, Error, PathAliases, Rev, RevId, Ts, REPORTS_PREFIX};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Deepest directory nesting `list` descends into; bounds the walk.
const MAX_DEPTH: usize = 32;

/// How many times `load` retries a read that raced an external edit.
const READ_ATTEMPTS: usize = 3;

/// `rusty_confined_fs::replace` stages a write in a sibling named
/// `.confined-<pid>-<n>.tmp`. Such names are never documents: `list` skips them,
/// including leftovers from a crash.
fn is_staging_name(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(".tmp")
}

/// A directory of markdown files as a [`DocStore`].
#[derive(Debug, Clone)]
pub struct FileStore {
    root: PathBuf,
}

fn io_err(path: &DocPath, e: io::Error) -> Error {
    match e.kind() {
        io::ErrorKind::NotFound => Error::NotFound(path.to_string()),
        _ => Error::Io(format!("{path}: {e}")),
    }
}

/// A modification time as the millisecond `Ts` a `Rev` carries. Only the
/// accepted timestamp is converted; a time before the epoch is `0`.
fn to_ms(t: SystemTime) -> Ts {
    let since = t.duration_since(UNIX_EPOCH).ok();
    since.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// What `load` compares before and after a read: the length and the
/// full-resolution modification time. Millisecond rounding is applied only to
/// the timestamp that is finally accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: SystemTime,
}

/// The stamp of `meta`. A platform or filesystem that reports no modification
/// time is an error, not a silent zero.
fn stamp_of(meta: &fs::Metadata) -> io::Result<Stamp> {
    Ok(Stamp {
        len: meta.len(),
        modified: meta.modified()?,
    })
}

/// Best-effort check that a read saw one version: the stamp did not change
/// across the read and the bytes read match the length. Not a snapshot; an
/// in-place edit that keeps the length and the timestamp can evade it.
fn read_was_stable(before: Stamp, after: Stamp, bytes_read: usize) -> bool {
    before == after && after.len == bytes_read as u64
}

impl FileStore {
    /// A store rooted at `root`, which must exist.
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, Error> {
        let root = root.into();
        if !root.is_dir() {
            return Err(Error::Io(format!("{}: not a directory", root.display())));
        }
        Ok(Self { root })
    }

    /// Body and revision of the file, or `None` if it does not exist.
    ///
    /// An external editor may rewrite the file mid-read. The length and the
    /// full-resolution mtime are compared before and after ([`read_was_stable`]),
    /// and the read is retried a few times before it fails. This is best-effort
    /// detection, not a snapshot or a guarantee against every in-place edit.
    fn load(&self, path: &DocPath) -> Result<Option<(String, Rev)>, Error> {
        for _ in 0..READ_ATTEMPTS {
            let mut file =
                match rusty_confined_fs::open_for_read(&self.root, Path::new(path.as_str())) {
                    Ok(f) => f,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                    Err(e) => return Err(io_err(path, e)),
                };
            let stamp = |f: &fs::File| f.metadata().and_then(|m| stamp_of(&m));
            let before = stamp(&file).map_err(|e| io_err(path, e))?;
            let mut body = String::new();
            file.read_to_string(&mut body)
                .map_err(|e| io_err(path, e))?;
            let after = stamp(&file).map_err(|e| io_err(path, e))?;
            if read_was_stable(before, after, body.len()) {
                let rev = Rev::derived(&body, to_ms(after.modified));
                return Ok(Some((body, rev)));
            }
        }
        Err(Error::Io(format!("{path}: changed while being read")))
    }

    /// The kind of entry `name` in directory `dir` (relative to the root), read
    /// through the confined listing. `None` if the directory or entry is absent.
    fn kind_of(&self, dir: &Path, name: &str) -> io::Result<Option<Kind>> {
        let entries = match rusty_confined_fs::list(&self.root, dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        Ok(entries.into_iter().find(|e| e.name == name).map(|e| e.kind))
    }

    /// The `rusty_vmd::conflicts` rule on a real tree: a proper ancestor that is
    /// not a directory (a file, or a symlink), or the target itself being a
    /// directory (even an empty one).
    fn check_path_conflict(&self, path: &DocPath) -> Result<(), Error> {
        let clash = |with: &str| Error::PathConflict {
            path: path.to_string(),
            with: with.into(),
        };
        let mut dir = PathBuf::new();
        let mut segments = path.as_str().split('/').peekable();
        while let Some(seg) = segments.next() {
            let kind = self.kind_of(&dir, seg).map_err(|e| io_err(path, e))?;
            dir.push(seg);
            let last = segments.peek().is_none();
            match kind {
                None => return Ok(()),
                Some(Kind::Dir) if last => return Err(clash(&dir.to_string_lossy())),
                Some(Kind::Dir) => {}
                Some(_) if last => return Ok(()),
                Some(_) => return Err(clash(&dir.to_string_lossy())),
            }
        }
        Ok(())
    }

    fn walk(&self, rel: &str, depth: usize, out: &mut Vec<DocPath>) -> io::Result<()> {
        if depth > MAX_DEPTH {
            return Ok(());
        }
        for entry in rusty_confined_fs::list(&self.root, Path::new(rel))? {
            let Some(name) = entry.name.to_str() else {
                continue;
            };
            if is_staging_name(name) {
                continue;
            }
            let rel_path = if rel.is_empty() {
                name.to_owned()
            } else {
                format!("{rel}/{name}")
            };
            match entry.kind {
                Kind::Dir if rel_path != REPORTS_PREFIX.trim_end_matches('/') => {
                    self.walk(&rel_path, depth + 1, out)?;
                }
                Kind::File => out.extend(DocPath::parse(&rel_path)),
                _ => {}
            }
        }
        Ok(())
    }
}

/// On Windows and macOS names differing only in case (and, on Windows, in
/// trailing dots or spaces) are one entry. This goes by the platform, not the
/// volume: a case-sensitive directory there is refused such a pair anyway, and a
/// case-insensitive mount elsewhere is not detected. Unicode normalization and
/// Windows short names are not covered.
impl PathAliases for FileStore {
    fn alias_key(&self, path: &str) -> String {
        if !cfg!(any(windows, target_os = "macos")) {
            return path.to_owned();
        }
        let segments = path.split('/').map(|s| {
            let s = if cfg!(windows) {
                s.trim_end_matches(['.', ' '])
            } else {
                s
            };
            s.to_uppercase()
        });
        segments.collect::<Vec<_>>().join("/")
    }
}

impl DocStore for FileStore {
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error> {
        let mut out = Vec::new();
        self.walk("", 0, &mut out)
            .map_err(|e| Error::Io(format!("{}: {e}", self.root.display())))?;
        out.retain(|p| p.as_str().starts_with(prefix));
        out.sort();
        Ok(out)
    }

    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error> {
        if ts.is_some() {
            return Err(Error::Unsupported("read_at: a file tree keeps no history"));
        }
        let (body, rev) = self
            .load(path)?
            .ok_or_else(|| Error::NotFound(path.to_string()))?;
        Ok(Document {
            path: path.clone(),
            rev,
            body,
        })
    }

    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        // `now` is only a fallback: the revision carries the persisted mtime.
        self.check_path_conflict(path)?;
        let head = self.load(path)?.map(|(_, r)| r.id);
        if head != base {
            return Err(Error::Conflict {
                path: path.to_string(),
                base: base.map(|b| b.0),
                head: head.map(|h| h.0),
            });
        }
        let rel = Path::new(path.as_str());
        if let Some(parent) = rel.parent().filter(|p| !p.as_os_str().is_empty()) {
            rusty_confined_fs::create_dir_all(&self.root, parent).map_err(|e| io_err(path, e))?;
        }
        rusty_confined_fs::replace(&self.root, rel, body.as_bytes())
            .map_err(|e| io_err(path, e))?;
        let at = rusty_confined_fs::open_for_read(&self.root, rel)
            .and_then(|f| f.metadata())
            .and_then(|m| m.modified())
            .map_or(now, to_ms);
        Ok(Rev::derived(body, at))
    }

    fn history(&self, _path: &DocPath) -> Result<Vec<Rev>, Error> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn stamp(len: u64, nanos: u64) -> Stamp {
        Stamp {
            len,
            modified: UNIX_EPOCH + Duration::from_nanos(nanos),
        }
    }

    #[test]
    fn an_unchanged_stamp_with_matching_bytes_is_stable() {
        let s = stamp(5, 1_000_000);
        assert!(read_was_stable(s, s, 5));
    }

    #[test]
    fn a_sub_millisecond_mtime_change_is_detected() {
        // Same millisecond once converted, but a different full-resolution time.
        let (a, b) = (stamp(5, 1_000_000), stamp(5, 1_000_500));
        assert_eq!(to_ms(a.modified), to_ms(b.modified));
        assert!(!read_was_stable(a, b, 5));
    }

    #[test]
    fn a_length_change_or_short_read_is_detected() {
        let s = stamp(5, 1_000_000);
        assert!(!read_was_stable(s, stamp(6, 1_000_000), 5));
        assert!(!read_was_stable(s, s, 4));
    }

    #[test]
    fn only_the_accepted_timestamp_is_rounded_to_milliseconds() {
        assert_eq!(to_ms(UNIX_EPOCH + Duration::from_nanos(1_999_999)), 1);
        assert_eq!(to_ms(UNIX_EPOCH - Duration::from_secs(1)), 0);
    }
}
