//! Files-on-disk [`DocStore`] adapter for `rusty_vmd`: a directory of markdown files.
//!
//! The behaviour a plain Forge directory has today, behind the one port.
//!
//! - **No history.** The revision id is derived from the content hash
//!   ([`Rev::derived`]), `at` is the file's mtime, `parent` is `None`, and
//!   `read` with a timestamp is [`Error::Unsupported`].
//! - **Symlink-safe.** Reads and directory creation go through
//!   `rusty_confined_fs`; a symlink anywhere below the root is refused. `list`
//!   skips symlinks. The root itself may be a symlink.
//! - **Atomic writes.** Temp file and rename via `rusty_atomic_file`.
//! - **Compare-and-set** is checked, then written: it protects against stale
//!   editors, not against two concurrent writers. `rusty_vmd`'s single-writer
//!   rule still applies.
//! - The reserved `reports/` directory is never listed.

use rusty_vmd::{DocPath, DocStore, Document, Error, Rev, RevId, Ts, REPORTS_PREFIX};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Deepest directory nesting `list` descends into; bounds the walk.
const MAX_DEPTH: usize = 32;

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
    fn load(&self, path: &DocPath) -> Result<Option<(String, Rev)>, Error> {
        let mut file = match rusty_confined_fs::open_for_read(&self.root, Path::new(path.as_str()))
        {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_err(path, e)),
        };
        let mut body = String::new();
        file.read_to_string(&mut body)
            .map_err(|e| io_err(path, e))?;
        let at = file
            .metadata()
            .map(|m| mtime_ms(&m))
            .map_err(|e| io_err(path, e))?;
        let rev = Rev::derived(&body, at);
        Ok(Some((body, rev)))
    }

    fn walk(&self, dir: &Path, rel: &str, depth: usize, out: &mut Vec<DocPath>) -> io::Result<()> {
        if depth > MAX_DEPTH {
            return Ok(());
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let rel_path = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if kind.is_dir() {
                if rel_path != REPORTS_PREFIX.trim_end_matches('/') {
                    self.walk(&entry.path(), &rel_path, depth + 1, out)?;
                }
            } else if kind.is_file() {
                out.extend(DocPath::parse(&rel_path));
            }
        }
        Ok(())
    }
}

impl DocStore for FileStore {
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error> {
        let mut out = Vec::new();
        self.walk(&self.root, "", 0, &mut out)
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
        rusty_atomic_file::write(&self.root.join(rel), body.as_bytes())
            .map_err(|e| io_err(path, e))?;
        Ok(Rev::derived(body, now))
    }

    fn history(&self, _path: &DocPath) -> Result<Vec<Rev>, Error> {
        Ok(Vec::new())
    }
}
