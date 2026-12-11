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
use rusty_vmd::{DocPath, DocStore, Document, Error, Rev, RevId, Ts, REPORTS_PREFIX};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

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

fn mtime_ms(meta: &fs::Metadata) -> Ts {
    let since = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
    since.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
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
    /// An external editor may rewrite the file mid-read; the size and mtime are
    /// compared before and after, and the read is retried a few times before it
    /// fails, so a mixed-version body is never reported as a revision.
    fn load(&self, path: &DocPath) -> Result<Option<(String, Rev)>, Error> {
        for _ in 0..READ_ATTEMPTS {
            let mut file =
                match rusty_confined_fs::open_for_read(&self.root, Path::new(path.as_str())) {
                    Ok(f) => f,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
                    Err(e) => return Err(io_err(path, e)),
                };
            let stamp = |f: &fs::File| f.metadata().map(|m| (m.len(), mtime_ms(&m)));
            let before = stamp(&file).map_err(|e| io_err(path, e))?;
            let mut body = String::new();
            file.read_to_string(&mut body)
                .map_err(|e| io_err(path, e))?;
            let after = stamp(&file).map_err(|e| io_err(path, e))?;
            if before == after && after.0 == body.len() as u64 {
                let rev = Rev::derived(&body, after.1);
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
            .map_or(now, |m| mtime_ms(&m));
        Ok(Rev::derived(body, at))
    }

    fn history(&self, _path: &DocPath) -> Result<Vec<Rev>, Error> {
        Ok(Vec::new())
    }
}
