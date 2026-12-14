//! Where a draft ends up: a revision, a conflict copy or a recovery file.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use rusty_fuse::Errno;
use rusty_vmd::{DocPath, DocStore, Error, ReportStore, RevId, Ts, Vmd};

use crate::names;
use crate::write::WritableVmdFs;

/// How many names are tried before giving up on a conflict copy or a
/// recovery file.
const ATTEMPTS: u32 = 100;

/// Where the content of a refused save went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// A conflict copy: a document in the store, at this path (D1109).
    Copy(String),
    /// A file in the recovery folder (D1109).
    File(PathBuf),
    /// Neither could be written, so it is only in memory.
    Memory(Vec<u8>),
}

/// A save the store did not take under its own name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejected {
    /// The document's path.
    pub path: String,
    /// Why: `Conflict` (the document changed elsewhere), `Inval` (not UTF-8
    /// text), `Io` (the store failed) or `NotSupported` (a scratch file left at
    /// unmount).
    pub reason: Errno,
    /// Where the content is now.
    pub kept: Kept,
}

/// The conflict copy a draft has made.
pub(crate) struct ConflictCopy {
    path: DocPath,
    rev: RevId,
    body: Vec<u8>,
}

/// A document being written.
pub(crate) struct Draft {
    /// The revision the next commit compares against; `None` for a file not
    /// yet stored.
    pub(crate) base: Option<RevId>,
    /// The content of `base`.
    pub(crate) saved: Vec<u8>,
    pub(crate) body: Vec<u8>,
    /// When `body` last changed.
    pub(crate) modified: Ts,
    /// Handles open for writing.
    pub(crate) writers: usize,
    pub(crate) copy: Option<ConflictCopy>,
    /// The content last put in the recovery folder, or already in the store
    /// under another name.
    pub(crate) recovered: Option<Vec<u8>>,
    /// The file was deleted or replaced: nothing more is saved.
    pub(crate) gone: bool,
    /// For a scratch file, what it may be renamed over.
    pub(crate) born: Option<Born>,
}

/// The documents beside a scratch file when it was made.
pub(crate) struct Born {
    pub(crate) dir: String,
    /// Each one's head and content, by path.
    pub(crate) heads: HashMap<String, (RevId, Vec<u8>)>,
}

impl Draft {
    /// A draft of `content`, the body of `base`, with no writer yet.
    pub(crate) fn new(base: Option<RevId>, content: Vec<u8>, modified: Ts) -> Self {
        Self {
            base,
            saved: match base {
                Some(_) => content.clone(),
                None => Vec::new(),
            },
            body: content,
            modified,
            writers: 0,
            copy: None,
            recovered: None,
            gone: false,
            born: None,
        }
    }

    /// Whether there is anything the store does not hold.
    pub(crate) fn changed(&self) -> bool {
        self.base.is_none() || self.body != self.saved
    }

    /// Whether this draft is a scratch file, never stored.
    pub(crate) fn is_scratch(&self, path: &str) -> bool {
        self.base.is_none() && names::is_scratch(path)
    }

    /// Whether a conflict copy or the recovery folder already holds this content.
    pub(crate) fn kept_elsewhere(&self) -> bool {
        self.copy.as_ref().is_some_and(|c| c.body == self.body)
            || self.recovered.as_ref() == Some(&self.body)
    }
}

/// Writes `body` to a new file in `dir`, never over an existing one.
fn write_recovery(dir: &Path, path: &str, body: &[u8], at: Ts) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    for attempt in 0..ATTEMPTS {
        let target = dir.join(names::recovery_file(path, at, attempt));
        let mut file = match File::create_new(&target) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        if let Err(e) = file.write_all(body).and_then(|()| file.sync_all()) {
            // A half-written file must not pass for the save.
            drop(file);
            return match fs::remove_file(&target) {
                Ok(()) => Err(e),
                Err(left) => Err(io::Error::other(format!("{e}; partial file left: {left}"))),
            };
        }
        return Ok(target);
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

impl<D, R> WritableVmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    /// Saves `draft` as one revision, if there is anything to save. A stale
    /// base makes a conflict copy before answering `Conflict`.
    pub(crate) fn commit(
        &self,
        rejected: &mut Vec<Rejected>,
        path: &str,
        draft: &mut Draft,
    ) -> Result<(), Errno> {
        if draft.gone || draft.is_scratch(path) {
            return Ok(());
        }
        if !draft.changed() {
            self.stored(path);
            return Ok(());
        }
        self.store(rejected, path, draft)
    }

    /// The store holds what `path` shows: nothing of it is kept in memory.
    fn stored(&self, path: &str) {
        let mut overlay = self.fs.overlay();
        overlay.files.remove(path);
        overlay.aside.remove(path);
    }

    /// Writes `draft` to the store at `path`, whatever its name.
    pub(crate) fn store(
        &self,
        rejected: &mut Vec<Rejected>,
        path: &str,
        draft: &mut Draft,
    ) -> Result<(), Errno> {
        if !draft.changed() {
            self.stored(path);
            return Ok(());
        }
        let text = std::str::from_utf8(&draft.body).map_err(|_| Errno::Inval)?;
        let text = text.to_owned();
        let doc = DocPath::parse(path).map_err(|e| self.fs.fail(path, e))?;
        let mut vmd = self.fs.vmd()?;
        let head = match vmd.read(&doc, None) {
            Ok(head) => Some(head),
            Err(Error::NotFound(_)) => None,
            Err(e) => return Err(self.fs.fail(path, e)),
        };
        let written = match head {
            Some(head) if head.body == text => Ok(head.rev.id),
            _ => vmd
                .write(&doc, &text, draft.base, (self.clock)())
                .map(|rev| rev.id),
        };
        match written {
            Ok(rev) => {
                draft.base = Some(rev);
                draft.saved.clone_from(&draft.body);
                self.stored(path);
                Ok(())
            }
            Err(e @ Error::Conflict { .. }) => {
                self.fs.note(path, e);
                self.keep_copy(&mut vmd, rejected, path, draft, &text);
                Err(Errno::Conflict)
            }
            Err(e) => Err(self.fs.fail(path, e)),
        }
    }

    /// Stores `text` beside `path` as its conflict copy. A draft has one copy,
    /// which later refusals add revisions to. A failure is recorded and leaves
    /// the content to the recovery folder.
    fn keep_copy(
        &self,
        vmd: &mut Vmd<D, R>,
        rejected: &mut Vec<Rejected>,
        path: &str,
        draft: &mut Draft,
        text: &str,
    ) {
        if draft.kept_elsewhere() {
            return;
        }
        let now = (self.clock)();
        if let Some(copy) = &mut draft.copy {
            match vmd.write(&copy.path, text, Some(copy.rev), now) {
                Ok(rev) => {
                    copy.rev = rev.id;
                    copy.body.clone_from(&draft.body);
                    return;
                }
                // Someone changed the copy; make another.
                Err(e) => self.fs.note(path, e),
            }
        }
        for attempt in 0..ATTEMPTS {
            let beside = names::conflict_copy(path, now, attempt);
            let written = DocPath::parse(&beside)
                .and_then(|doc| vmd.write(&doc, text, None, now).map(|rev| (doc, rev)));
            match written {
                Ok((doc, rev)) => {
                    rejected.push(Rejected {
                        path: path.to_owned(),
                        reason: Errno::Conflict,
                        kept: Kept::Copy(beside),
                    });
                    draft.copy = Some(ConflictCopy {
                        path: doc,
                        rev: rev.id,
                        body: draft.body.clone(),
                    });
                    return;
                }
                Err(Error::Conflict { .. } | Error::PathConflict { .. }) => {}
                Err(e) => return self.fs.note(path, e),
            }
        }
    }

    /// Puts `body` in the recovery folder, or keeps it in memory.
    pub(crate) fn recover(
        &self,
        rejected: &mut Vec<Rejected>,
        path: &str,
        body: Vec<u8>,
        reason: Errno,
    ) {
        let kept = match write_recovery(&self.recovery, path, &body, (self.clock)()) {
            Ok(file) => Kept::File(file),
            Err(e) => {
                eprintln!("rusty_fuse_vmd: the recovery folder could not be written: {e}");
                Kept::Memory(body)
            }
        };
        eprintln!("rusty_fuse_vmd: a save was not stored; see WritableVmdFs::rejected");
        rejected.push(Rejected {
            path: path.to_owned(),
            reason,
            kept,
        });
    }

    /// Commits `draft` with no more writes expected: what the store will not take
    /// goes to the recovery folder, once.
    pub(crate) fn settle(&self, rejected: &mut Vec<Rejected>, path: &str, draft: &mut Draft) {
        if let Err(reason) = self.commit(rejected, path, draft) {
            if !draft.kept_elsewhere() {
                draft.recovered = Some(draft.body.clone());
                self.recover(rejected, path, draft.body.clone(), reason);
            }
        }
    }
}
