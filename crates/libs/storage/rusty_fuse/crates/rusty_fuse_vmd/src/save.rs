//! Where a draft ends up: a revision, a conflict copy or a recovery file.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use rusty_fuse::Errno;
use rusty_vmd::{DocPath, DocStore, Error, ReportStore, RevId, Ts, Vmd};

use crate::journal::Journal;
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
    /// A write was refused for size, so `body` is not what the program wrote.
    pub(crate) too_large: bool,
    /// When the file was emptied and closed, if it is waiting for a write to
    /// follow before the empty state is stored.
    pub(crate) held: Option<Ts>,
    /// A program wrote or truncated this draft, so a save of it is the
    /// program's choice even if the content ends up as it was.
    pub(crate) touched: bool,
    /// The unsaved content on disk, while there is any (see `journal.rs`).
    pub(crate) journal: Option<Journal>,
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
            too_large: false,
            held: None,
            touched: false,
            journal: None,
        }
    }

    /// Drops the journal once nothing in it is needed: the store holds the
    /// content, or a conflict copy or recovery file does, or the draft is gone.
    pub(crate) fn tidy(&mut self) {
        if self.gone || !self.changed() || self.kept_elsewhere() {
            self.journal = None;
        }
    }

    /// Tells the journal the draft's path or base changed.
    pub(crate) fn note_moved(&mut self, path: &str) {
        let Some(journal) = &mut self.journal else {
            return;
        };
        if let Err(e) = journal.moved(path, self.base) {
            eprintln!("rusty_fuse_vmd: the draft journal of {path} failed: {e}");
        }
    }

    /// Whether there is anything the store does not hold.
    pub(crate) fn changed(&self) -> bool {
        self.base.is_none() || self.body != self.saved
    }

    /// Whether a stored file was emptied: the first half of a save that opens,
    /// truncates, closes, and writes in a second open.
    pub(crate) fn emptied(&self) -> bool {
        let blank = self.body.is_empty() && !self.saved.is_empty();
        !self.gone && !self.too_large && self.base.is_some() && blank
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
            if draft.touched {
                self.release_stranded(path);
            }
            draft.tidy();
            return Ok(());
        }
        let result = self.store(rejected, path, draft);
        draft.tidy();
        result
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
            if draft.touched {
                self.release_stranded(path);
            }
            draft.tidy();
            return Ok(());
        }
        // A write the cap refused left the draft short: never store it as the file.
        if draft.too_large {
            return Err(Errno::FileTooLarge);
        }
        let text = std::str::from_utf8(&draft.body).map_err(|_| Errno::Inval)?;
        let text = text.to_owned();
        let doc = DocPath::parse(path).map_err(|e| self.fs.refuse(path, e))?;
        let mut vmd = self.fs.vmd()?;
        let head = match vmd.read(&doc, None) {
            Ok(head) => Some(head),
            Err(Error::NotFound(_)) => None,
            Err(e) => return Err(self.fs.refuse(path, e)),
        };
        let written = match head {
            Some(head) if head.body == text => Ok(head.rev.id),
            _ => vmd
                .write(&doc, &text, draft.base, (self.clock)())
                .map(|rev| rev.id),
        };
        match written {
            Ok(rev) => {
                self.release_stranded(path);
                draft.base = Some(rev);
                draft.saved.clone_from(&draft.body);
                self.stored(path);
                Ok(())
            }
            Err(e @ Error::Conflict { .. }) => {
                self.fs.remember(path, e);
                // An emptied file is not worth a copy of nothing.
                if !draft.body.is_empty() {
                    self.keep_copy(&mut vmd, rejected, path, draft, &text);
                }
                Err(Errno::Conflict)
            }
            Err(e) => Err(self.fs.refuse(path, e)),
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
                Err(e) => self.fs.remember(path, e),
            }
        }
        for attempt in 0..ATTEMPTS {
            let beside = names::conflict_copy(path, now, attempt);
            let written = DocPath::parse(&beside)
                .and_then(|doc| vmd.write(&doc, text, None, now).map(|rev| (doc, rev)));
            match written {
                Ok((doc, rev)) => {
                    self.reject(
                        rejected,
                        Rejected {
                            path: path.to_owned(),
                            reason: Errno::Conflict,
                            kept: Kept::Copy(beside),
                        },
                    );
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
        match &kept {
            Kept::File(file) => eprintln!(
                "rusty_fuse_vmd: {path} was not stored ({reason:?}); kept in {}",
                file.display()
            ),
            _ => eprintln!(
                "rusty_fuse_vmd: {path} was not stored ({reason:?}) and is only in memory"
            ),
        }
        self.reject(
            rejected,
            Rejected {
                path: path.to_owned(),
                reason,
                kept,
            },
        );
    }

    /// Lists a refused save for [`WritableVmdFs::rejected`] and the health report.
    fn reject(&self, rejected: &mut Vec<Rejected>, save: Rejected) {
        self.fs.log_save(&save);
        rejected.push(save);
    }

    /// Commits `draft` with no more writes expected: what the store will not take
    /// goes to the recovery folder, once.
    pub(crate) fn settle(&self, rejected: &mut Vec<Rejected>, path: &str, draft: &mut Draft) {
        if let Err(reason) = self.commit(rejected, path, draft) {
            // Nothing to keep: the store still has the file as it was.
            if draft.body.is_empty() {
                return;
            }
            if !draft.kept_elsewhere() {
                draft.recovered = Some(draft.body.clone());
                self.recover(rejected, path, draft.body.clone(), reason);
                self.strand(rejected, path, draft);
            }
            draft.tidy();
        }
    }

    /// If the content reached no file, the journal is its last copy: it moves
    /// to the mount's own keeping, locked until the process ends and then left
    /// for the next mount to replay.
    fn strand(&self, rejected: &[Rejected], draft_path: &str, draft: &mut Draft) {
        let only_in_memory = matches!(rejected.last().map(|r| &r.kept), Some(Kept::Memory(_)));
        if let (true, Some(mut journal)) = (only_in_memory, draft.journal.take()) {
            journal.keep();
            self.stranded
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((draft_path.to_owned(), journal));
        }
    }

    /// The content stranded for `path` is superseded: a later save of the path
    /// went through, or the document was deleted. Removes those journals.
    pub(crate) fn release_stranded(&self, path: &str) {
        let mut stranded =
            (self.stranded.lock()).unwrap_or_else(std::sync::PoisonError::into_inner);
        for (_, journal) in stranded.iter_mut().filter(|(p, _)| p == path) {
            journal.release();
        }
        stranded.retain(|(p, _)| p != path);
    }

    /// Replays the drafts a killed mount left in the journal directory, each
    /// through the ordinary save: a revision if its base is still the head, else
    /// a conflict copy or a recovery file. Returns how many it dealt with.
    ///
    /// # Errors
    /// The journal directory cannot be read. Without [`WritableVmdFs::with_journal`]
    /// there is nothing to do.
    pub fn recover_drafts(&self) -> io::Result<usize> {
        let Some(dir) = &self.journal else {
            return Ok(0);
        };
        let found = crate::journal::find(dir)?;
        let mut writes = self
            .writes()
            .map_err(|_| io::Error::other("lock poisoned"))?;
        let count = found.len();
        for crate::journal::Found { replayed, journal } in found {
            let rejected = &mut writes.rejected;
            let path = replayed.path;
            let mut draft = Draft::new(replayed.base, Vec::new(), (self.clock)());
            draft.body = replayed.body;
            draft.too_large = replayed.too_large;
            draft.journal = Some(journal);
            eprintln!("rusty_fuse_vmd: replaying the unsaved draft of {path}");
            // An emptied stored file is half a save: as at a kill, the store
            // keeps its content.
            if draft.body.is_empty() && draft.base.is_some() {
                continue;
            }
            if draft.too_large || names::is_scratch(&path) {
                let reason = match draft.too_large {
                    true => Errno::FileTooLarge,
                    false => Errno::NotSupported,
                };
                draft.recovered = Some(draft.body.clone());
                self.recover(rejected, &path, draft.body.clone(), reason);
                self.strand(rejected, &path, &mut draft);
                draft.tidy();
                continue;
            }
            self.settle(rejected, &path, &mut draft);
        }
        Ok(count)
    }
}
