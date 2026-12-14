//! Writes to existing documents: one in-memory draft per document, shared by the
//! handles open for writing it and committed by compare-and-set.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};

use rusty_fuse::{
    Attr, Cookie, DirSink, Entry, Errno, Filesystem, Handle, Name, NodeId, NodeKind, OpenFlags,
    Verifier, Writable,
};
use rusty_vmd::{DocPath, DocStore, Error, ReportStore, RevId, Ts, Vmd, REPORTS_PREFIX};

use crate::tree::Node;
use crate::{copy_at, time, VmdFs};

/// The largest draft, so a wild offset cannot take all memory.
const DRAFT_MAX: usize = 64 * 1024 * 1024;

/// Unsaved content and when it changed.
type Unsaved = (Arc<[u8]>, Ts);

/// A save the store did not take, kept so that nothing is lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rejected {
    /// The document's path.
    pub path: String,
    /// What would have been saved.
    pub body: Vec<u8>,
    /// Why not: `Conflict` (the document changed elsewhere), `Inval` (not
    /// UTF-8 text) or `Io` (the store failed).
    pub reason: Errno,
}

/// A document being written.
struct Draft {
    /// The revision the next commit compares against.
    base: RevId,
    /// The content of `base`.
    saved: Vec<u8>,
    body: Vec<u8>,
    /// When `body` last changed.
    modified: Ts,
    /// Handles open for writing.
    writers: usize,
}

impl Draft {
    fn changed(&self) -> bool {
        self.body != self.saved
    }
}

#[derive(Default)]
struct Writes {
    drafts: HashMap<String, Draft>,
    /// Write handles: the node and the path of its draft.
    handles: HashMap<u64, (NodeId, String)>,
    rejected: Vec<Rejected>,
}

impl Writes {
    /// The path behind write handle `fh`, which must belong to `id`.
    fn path_of(&self, id: NodeId, fh: Handle) -> Result<&str, Errno> {
        match self.handles.get(&fh.0) {
            Some((owner, path)) if *owner == id => Ok(path),
            _ => Err(Errno::BadHandle),
        }
    }

    fn draft(&mut self, id: NodeId, fh: Handle) -> Result<&mut Draft, Errno> {
        let path = self.path_of(id, fh)?.to_owned();
        self.drafts.get_mut(&path).ok_or(Errno::BadHandle)
    }
}

/// A [`VmdFs`] that also takes writes to existing documents
/// ([`rusty_fuse::Writable`]). Made by [`VmdFs::writable`].
///
/// # Behaviour
/// - **One draft per document.** The first open for writing takes the head
///   revision as its base; every handle open for writing that document shares
///   the draft until the last of them is released.
/// - **Commit.** `flush` writes one revision by compare-and-set on the base.
///   Releasing the last handle commits too, but cannot report. Content equal to
///   the base or to the head makes no revision.
/// - **Seeing a draft.** While it holds unsaved changes, `lookup`, `getattr` and
///   new opens show it; other writers of the store are not affected.
/// - **Refused saves.** A stale base is `Conflict`, content that is not UTF-8 is
///   `Inval`. The draft stays while a handle is open; when the last one is
///   released it moves to [`WritableVmdFs::rejected`], held in memory only, and
///   the path shows the store's head again.
/// - **The guarantee covers open to commit.** A writer that read earlier and
///   opened for writing after the document changed takes the new head as its
///   base; the other version stays in the store's history. It also depends on
///   the store's `write` being an atomic compare-and-set, which
///   `rusty_vmd_files` does not promise.
/// - **Refused outright.** Reports are `ReadOnly`; a draft over 64 MiB is
///   `FileTooLarge`. There is no create, remove or rename.
pub struct WritableVmdFs<D, R> {
    fs: VmdFs<D, R>,
    writes: Mutex<Writes>,
    clock: Box<dyn Fn() -> Ts + Send + Sync>,
}

impl<D, R> VmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    /// Serves `vmd` with writes to existing documents. `clock` gives the time,
    /// in milliseconds since the Unix epoch, stamped on each new revision.
    #[must_use]
    pub fn writable(
        vmd: Vmd<D, R>,
        clock: impl Fn() -> Ts + Send + Sync + 'static,
    ) -> WritableVmdFs<D, R> {
        WritableVmdFs {
            fs: VmdFs::new(vmd),
            writes: Mutex::new(Writes::default()),
            clock: Box::new(clock),
        }
    }
}

/// The size `len` as one a draft may have.
fn sized(len: u64) -> Result<usize, Errno> {
    match usize::try_from(len) {
        Ok(len) if len <= DRAFT_MAX => Ok(len),
        _ => Err(Errno::FileTooLarge),
    }
}

impl<D, R> WritableVmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    /// Every save the store did not take, oldest first. None is ever dropped
    /// while this value lives; nothing is written anywhere.
    #[must_use]
    pub fn rejected(&self) -> Vec<Rejected> {
        self.writes_even_if_poisoned().rejected.clone()
    }

    /// As [`VmdFs::failures`].
    #[must_use]
    pub fn failures(&self) -> Vec<(String, Error)> {
        self.fs.failures()
    }

    /// As [`VmdFs::unnameable`].
    #[must_use]
    pub fn unnameable(&self) -> Vec<String> {
        self.fs.unnameable()
    }

    fn writes(&self) -> Result<MutexGuard<'_, Writes>, Errno> {
        self.writes.lock().map_err(|_| Errno::Io)
    }

    // For the calls that must not lose what was written.
    fn writes_even_if_poisoned(&self) -> MutexGuard<'_, Writes> {
        self.writes.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Saves `draft` as one revision, if there is anything to save.
    fn commit(&self, path: &str, draft: &mut Draft) -> Result<(), Errno> {
        if !draft.changed() {
            return Ok(());
        }
        let text = std::str::from_utf8(&draft.body).map_err(|_| Errno::Inval)?;
        let doc = DocPath::parse(path).map_err(|e| self.fs.fail(path, e))?;
        let mut vmd = self.fs.vmd()?;
        let head = vmd.read(&doc, None).map_err(|e| self.fs.fail(path, e))?;
        if head.body == text {
            draft.base = head.rev.id;
        } else {
            let written = vmd.write(&doc, text, Some(draft.base), (self.clock)());
            draft.base = match written {
                Ok(rev) => rev.id,
                Err(e @ Error::Conflict { .. }) => {
                    self.fs.note(path, e);
                    return Err(Errno::Conflict);
                }
                Err(e) => return Err(self.fs.fail(path, e)),
            };
        }
        draft.saved.clone_from(&draft.body);
        Ok(())
    }

    /// A new draft of the document at `path`, based on its head.
    fn draft_of_head(&self, path: &str) -> Result<Draft, Errno> {
        match self.fs.resolve(path)? {
            Node::Dir => return Err(Errno::IsDir),
            _ if path.starts_with(REPORTS_PREFIX) => return Err(Errno::ReadOnly),
            _ => {}
        }
        let doc = DocPath::parse(path).map_err(|e| self.fs.fail(path, e))?;
        let read = self.fs.vmd()?.read(&doc, None);
        let head = read.map_err(|e| self.fs.fail(path, e))?;
        let body = head.body.into_bytes();
        Ok(Draft {
            base: head.rev.id,
            saved: body.clone(),
            body,
            modified: head.rev.at,
            writers: 0,
        })
    }

    fn open_to_write(&self, id: NodeId) -> Result<Handle, Errno> {
        let path = self.fs.path(id)?;
        let mut writes = self.writes()?;
        if !writes.drafts.contains_key(&path) {
            let draft = self.draft_of_head(&path)?;
            writes.drafts.insert(path.clone(), draft);
        }
        if let Some(draft) = writes.drafts.get_mut(&path) {
            draft.writers += 1;
        }
        let fh = self.fs.next_handle.fetch_add(1, Ordering::Relaxed);
        writes.handles.insert(fh, (id, path));
        Ok(Handle(fh))
    }

    /// The unsaved content of `id` and when it changed, if it has any.
    fn unsaved(&self, id: NodeId) -> Result<Option<Unsaved>, Errno> {
        let path = self.fs.path(id)?;
        let writes = self.writes()?;
        let draft = writes.drafts.get(&path).filter(|d| d.changed());
        Ok(draft.map(|d| (Arc::from(d.body.as_slice()), d.modified)))
    }

    /// `attr` as this filesystem shows it: documents writable, drafts in place.
    fn shown(&self, id: NodeId, mut attr: Attr) -> Result<Attr, Errno> {
        if attr.kind != NodeKind::File || self.fs.path(id)?.starts_with(REPORTS_PREFIX) {
            return Ok(attr);
        }
        attr.perm = 0o644;
        if let Some((body, modified)) = self.unsaved(id)? {
            attr.size = body.len() as u64;
            attr.mtime = time(modified);
            attr.ctime = attr.mtime;
        }
        Ok(attr)
    }
}

impl<D, R> Filesystem for WritableVmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        let mut entry = self.fs.lookup(parent, name)?;
        match self.shown(entry.id, entry.attr) {
            Ok(attr) => entry.attr = attr,
            Err(e) => {
                self.fs.forget(entry.id, 1);
                return Err(e);
            }
        }
        Ok(entry)
    }

    fn getattr(&self, id: NodeId) -> Result<Attr, Errno> {
        self.shown(id, self.fs.getattr(id)?)
    }

    fn readdir(
        &self,
        dir: NodeId,
        cookie: Cookie,
        verifier: Verifier,
        sink: &mut dyn DirSink,
    ) -> Result<Verifier, Errno> {
        self.fs.readdir(dir, cookie, verifier, sink)
    }

    fn open(&self, id: NodeId, flags: OpenFlags) -> Result<Handle, Errno> {
        if flags.write {
            return self.open_to_write(id);
        }
        let Some((body, _)) = self.unsaved(id)? else {
            return self.fs.open(id, flags);
        };
        let fh = self.fs.next_handle.fetch_add(1, Ordering::Relaxed);
        self.fs.handles()?.insert(fh, (id, body));
        Ok(Handle(fh))
    }

    fn read(&self, id: NodeId, fh: Handle, offset: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        {
            let mut writes = self.writes()?;
            if writes.handles.contains_key(&fh.0) {
                return Ok(copy_at(&writes.draft(id, fh)?.body, offset, buf));
            }
        }
        if fh == Handle::NONE {
            if let Some((body, _)) = self.unsaved(id)? {
                return Ok(copy_at(&body, offset, buf));
            }
        }
        self.fs.read(id, fh, offset, buf)
    }

    fn release(&self, id: NodeId, fh: Handle) {
        let mut writes = self.writes_even_if_poisoned();
        let Some((_, path)) = writes.handles.remove(&fh.0) else {
            drop(writes);
            self.fs.release(id, fh);
            return;
        };
        let Some(mut draft) = writes.drafts.remove(&path) else {
            return;
        };
        draft.writers = draft.writers.saturating_sub(1);
        if draft.writers > 0 {
            writes.drafts.insert(path, draft);
            return;
        }
        // The lock is still held, so no new writer takes a base before this lands.
        if let Err(reason) = self.commit(&path, &mut draft) {
            if writes.rejected.is_empty() {
                eprintln!("rusty_fuse_vmd: a save was refused; see WritableVmdFs::rejected");
            }
            writes.rejected.push(Rejected {
                path,
                body: draft.body,
                reason,
            });
        }
    }

    fn forget(&self, id: NodeId, nlookup: u64) {
        self.fs.forget(id, nlookup);
    }
}

impl<D, R> Writable for WritableVmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    fn write(&self, id: NodeId, fh: Handle, offset: u64, data: &[u8]) -> Result<usize, Errno> {
        let mut writes = self.writes()?;
        let draft = writes.draft(id, fh)?;
        let end = offset.checked_add(data.len() as u64);
        let end = sized(end.ok_or(Errno::FileTooLarge)?)?;
        if data.is_empty() {
            return Ok(0);
        }
        if draft.body.len() < end {
            draft.body.resize(end, 0);
        }
        draft.body[end - data.len()..end].copy_from_slice(data);
        draft.modified = (self.clock)();
        Ok(data.len())
    }

    fn set_len(&self, id: NodeId, fh: Handle, len: u64) -> Result<(), Errno> {
        let mut writes = self.writes()?;
        let draft = writes.draft(id, fh)?;
        draft.body.resize(sized(len)?, 0);
        draft.modified = (self.clock)();
        Ok(())
    }

    fn flush(&self, id: NodeId, fh: Handle) -> Result<(), Errno> {
        let mut writes = self.writes()?;
        let path = writes.path_of(id, fh)?.to_owned();
        let draft = writes.drafts.get_mut(&path).ok_or(Errno::BadHandle)?;
        self.commit(&path, draft)
    }
}
