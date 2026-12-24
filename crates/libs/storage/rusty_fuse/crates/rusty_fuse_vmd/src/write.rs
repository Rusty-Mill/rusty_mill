//! Writes through the port: one in-memory draft per document, shared by the
//! handles open for writing it and committed by compare-and-set.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use rusty_fuse::{
    Attr, Cookie, DirSink, Entry, Errno, Filesystem, Handle, Name, NodeId, NodeKind, OpenFlags,
    Ttl, Verifier, Writable,
};
use rusty_vmd::{DocPath, DocStore, Error, ReportStore, Ts, Vmd, REPORTS_PREFIX};

use crate::journal::Journal;
use crate::save::{Draft, Rejected};
use crate::tree::{self, Node};
use crate::{attr, copy_at, names, time, VmdFs};

/// The largest draft, so a wild offset cannot take all memory.
const DRAFT_MAX: usize = 64 * 1024 * 1024;

/// How long an emptied file waits for a write to follow, in milliseconds.
const HOLD_MS: Ts = 2_000;

/// Unsaved content and when it changed.
type Unsaved = (Arc<[u8]>, Ts);

/// A draft and the path it is for.
pub(crate) struct Open {
    pub(crate) path: String,
    pub(crate) draft: Draft,
}

#[derive(Default)]
pub(crate) struct Writes {
    pub(crate) drafts: HashMap<u64, Open>,
    /// The draft that a path shows and that a new writer joins. A draft whose
    /// content was refused and kept elsewhere is no longer the path's: its
    /// handles go on with it, and the path shows the store again.
    pub(crate) current: HashMap<String, u64>,
    /// Write handles: the node and the draft.
    handles: HashMap<u64, (NodeId, u64)>,
    pub(crate) rejected: Vec<Rejected>,
}

impl Writes {
    /// The draft behind write handle `fh`, which must belong to `id`.
    fn key(&self, id: NodeId, fh: Handle) -> Result<u64, Errno> {
        match self.handles.get(&fh.0) {
            Some((owner, key)) if *owner == id => Ok(*key),
            _ => Err(Errno::BadHandle),
        }
    }

    fn open(&mut self, id: NodeId, fh: Handle) -> Result<&mut Open, Errno> {
        let key = self.key(id, fh)?;
        self.drafts.get_mut(&key).ok_or(Errno::BadHandle)
    }

    fn draft(&mut self, id: NodeId, fh: Handle) -> Result<&mut Draft, Errno> {
        Ok(&mut self.open(id, fh)?.draft)
    }

    /// The draft `path` shows, if it has one.
    pub(crate) fn at(&self, path: &str) -> Option<&Draft> {
        let open = self.drafts.get(self.current.get(path)?)?;
        Some(&open.draft)
    }
}

/// Whether `path` is the reports directory or inside it.
fn is_report(path: &str) -> bool {
    path.starts_with(REPORTS_PREFIX) || REPORTS_PREFIX.strip_suffix('/') == Some(path)
}

/// A [`VmdFs`] that also takes writes ([`rusty_fuse::Writable`]). Made by
/// [`VmdFs::writable`].
///
/// # Behaviour
/// - **One draft per document.** The first open for writing takes the head
///   revision as its base; every handle open for writing that document shares
///   the draft until the last of them is released. A draft with no unsaved
///   change takes the head again when another writer joins it. A draft whose
///   refused content has been kept elsewhere leaves its path: its handles go on
///   with it, and the next open starts from the store.
/// - **Commit.** `flush` and `finish` write one revision by compare-and-set on
///   the base. Releasing the last handle commits too, but cannot report. Content equal to
///   the base or to the head makes no revision. A stored file that is emptied and
///   closed waits up to two seconds (the clock's) for a write to follow, which
///   is how programs that truncate in one open and write in another save, so the
///   empty state is not a revision; a flush, a rename or delete, the next look
///   at the tree after the wait, or unmount stores it.
/// - **New files** are held in memory until they are committed the same way.
///   Editors' scratch names (`~$*`, `.~*`, `*.tmp`, `*~`, `.*.swp`, `4913`)
///   are never stored; [`WritableVmdFs::save_leftovers`] puts what is left of
///   them in the recovery folder.
/// - **Delete and rename** (D1110). A deletion keeps the history. A file renamed
///   onto a document saves it, compare-and-set against that document as it was
///   when the file was made. A document renamed to a scratch name is only hidden
///   until it is renamed back, written again, or the scratch name is removed. A
///   directory with no document lasts until unmount.
/// - **Seeing a draft.** While it holds unsaved changes, `lookup`, `getattr` and
///   new opens show it; other writers of the store are not affected.
/// - **Refused saves** (D1109). A stale base makes a conflict copy beside the
///   document, `name (conflict, time).ext`, and answers `Conflict`. Content the
///   store cannot hold (not UTF-8, or the store failed) goes to the recovery
///   folder at `finish` or at the last release. Both are listed by
///   [`WritableVmdFs::rejected`].
/// - **The guarantee covers open to commit.** A writer that read earlier and
///   opened for writing after the document changed takes the new head as its
///   base; the other version stays in the store's history. It also depends on
///   the store's `write` being an atomic compare-and-set, which
///   `rusty_vmd_files` does not promise.
/// - **Refused outright.** Reports are `ReadOnly`. A write that would take a
///   draft over 64 MiB is `FileTooLarge`, and that draft is never stored, since
///   it would be cut short: what fits goes to the recovery folder at the last
///   release, and the stored file stays as it was.
pub struct WritableVmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    pub(crate) fs: VmdFs<D, R>,
    writes: Mutex<Writes>,
    pub(crate) clock: Box<dyn Fn() -> Ts + Send + Sync>,
    /// Where content the store cannot hold is written.
    pub(crate) recovery: PathBuf,
    /// Where unsaved drafts are journaled, if they are.
    pub(crate) journal: Option<PathBuf>,
    journal_warned: AtomicBool,
    /// Journals of content that could be written nowhere else; see `strand`.
    pub(crate) stranded: Mutex<Vec<(String, Journal)>>,
}

impl<D, R> VmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    /// Serves `vmd` with writes. `clock` gives the time, in milliseconds since
    /// the Unix epoch, stamped on each new revision. `recovery` is a host
    /// directory, created when first needed, for saves the store cannot hold;
    /// it must not be inside the mount point.
    #[must_use]
    pub fn writable(
        vmd: Vmd<D, R>,
        clock: impl Fn() -> Ts + Send + Sync + 'static,
        recovery: impl Into<PathBuf>,
    ) -> WritableVmdFs<D, R> {
        let recovery = recovery.into();
        let mut fs = VmdFs::new(vmd);
        fs.recovery = Some(recovery.clone());
        WritableVmdFs {
            fs,
            writes: Mutex::new(Writes::default()),
            clock: Box::new(clock),
            recovery,
            journal: None,
            journal_warned: AtomicBool::new(false),
            stranded: Mutex::new(Vec::new()),
        }
    }
}

/// The journal folder for `recovery`: a sibling named like it with `.journal`
/// added, so `/d/x.recovery/` and `/d/x.recovery` both give `/d/x.recovery.journal`.
/// A path with no final component (a root) gets `journal` inside it.
#[must_use]
pub fn journal_beside(recovery: &Path) -> PathBuf {
    match (recovery.parent(), recovery.file_name()) {
        (Some(parent), Some(name)) => {
            let mut name = name.to_owned();
            name.push(".journal");
            parent.join(name)
        }
        _ => recovery.join("journal"),
    }
}

/// One change to a draft, as the journal records it.
enum Op<'a> {
    Write(u64, &'a [u8]),
    Len(u64),
    TooLarge,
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
    /// Journals unsaved drafts in `dir` (created when first needed, outside the
    /// mount point; not a database, so no third database file). A mount that is
    /// killed leaves them, and [`WritableVmdFs::recover_drafts`] saves them at the
    /// next start. Records are written as they happen but not synced, so they
    /// survive the process being killed, not necessarily a power loss. Scratch
    /// files are not journaled. A journal that cannot be written is reported
    /// once on stderr and the draft goes on without it.
    #[must_use]
    pub fn with_journal(mut self, dir: impl Into<PathBuf>) -> Self {
        self.journal = Some(dir.into());
        self
    }

    /// As [`WritableVmdFs::with_journal`], in a folder named like the recovery
    /// folder with `.journal` added, beside it and not inside, where the
    /// mount-health listing of recovery files would count it.
    #[must_use]
    pub fn with_journal_beside_recovery(self) -> Self {
        let dir = journal_beside(&self.recovery);
        self.with_journal(dir)
    }

    /// Records `op`, which `open.draft` has already undergone.
    fn journal_op(&self, open: &mut Open, op: &Op<'_>) {
        let Some(dir) = &self.journal else {
            return;
        };
        let Open { path, draft } = open;
        // A deleted file's writes must not bring it back after a kill.
        if draft.gone || draft.is_scratch(path) {
            return;
        }
        let done = match &mut draft.journal {
            Some(j) => match *op {
                Op::Write(at, data) => j.wrote(at, data),
                Op::Len(len) => j.truncated(len),
                Op::TooLarge => j.too_large(),
            },
            None => {
                let name = format!(
                    "{}-{}-{}",
                    (self.clock)(),
                    std::process::id(),
                    self.handle()
                );
                Journal::create(dir, &name, path, draft.base, &draft.body).and_then(|mut j| {
                    if draft.too_large {
                        j.too_large()?;
                    }
                    draft.journal = Some(j);
                    Ok(())
                })
            }
        };
        if let Err(e) = done {
            if !self.journal_warned.swap(true, Ordering::Relaxed) {
                eprintln!("rusty_fuse_vmd: drafts are not journaled: {e}");
            }
        }
    }

    /// Every save the store did not take under its own name, oldest first.
    #[must_use]
    pub fn rejected(&self) -> Vec<Rejected> {
        self.writes_even_if_poisoned().rejected.clone()
    }

    /// Saves every draft still in memory, as at unmount: documents are
    /// committed, and non-empty scratch files go to the recovery folder in case
    /// the name was matched wrongly. Also run when this value is dropped.
    pub fn save_leftovers(&self) {
        let mut writes = self.writes_even_if_poisoned();
        let drafts = std::mem::take(&mut writes.drafts);
        let standing: Vec<u64> = writes.current.values().copied().collect();
        writes.current.clear();
        writes.handles.clear();
        for (key, Open { path, mut draft }) in drafts {
            // A held draft whose path something else took over is never stored.
            if draft.gone || (draft.held.is_some() && !standing.contains(&key)) {
                continue;
            }
            if !draft.is_scratch(&path) {
                self.settle(&mut writes.rejected, &path, &mut draft);
                continue;
            }
            self.fs.overlay().files.remove(&path);
            if !draft.body.is_empty() && !draft.kept_elsewhere() {
                self.recover(&mut writes.rejected, &path, draft.body, Errno::NotSupported);
            }
        }
    }

    /// Stores the emptied files nothing was written to for `HOLD_MS`. Run at the
    /// start of calls that look at the tree, so no timer is needed.
    fn flush_held(&self) {
        let Ok(mut writes) = self.writes() else {
            return;
        };
        let now = (self.clock)();
        let standing: Vec<u64> = writes.current.values().copied().collect();
        let due: Vec<u64> = (writes.drafts.iter())
            .filter(|(_, o)| o.draft.writers == 0)
            .filter(|(_, o)| {
                o.draft
                    .held
                    .is_some_and(|t| now.saturating_sub(t) >= HOLD_MS)
            })
            .map(|(&key, _)| key)
            .collect();
        for key in due {
            let Writes {
                drafts, rejected, ..
            } = &mut *writes;
            // Not standing for its path any more: nothing to store.
            if let Some(open) = drafts.get_mut(&key).filter(|_| standing.contains(&key)) {
                self.settle(rejected, &open.path, &mut open.draft);
            }
            self.detach(&mut writes, key);
            writes.drafts.remove(&key);
        }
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

    pub(crate) fn writes(&self) -> Result<MutexGuard<'_, Writes>, Errno> {
        self.writes.lock().map_err(|_| Errno::Io)
    }

    // For the calls that must not lose what was written.
    pub(crate) fn writes_even_if_poisoned(&self) -> MutexGuard<'_, Writes> {
        self.writes.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn handle(&self) -> u64 {
        self.fs.next_handle.fetch_add(1, Ordering::Relaxed)
    }

    /// A new draft of the document at `path`, based on its head.
    fn draft_of_head(&self, path: &str) -> Result<Draft, Errno> {
        match self.fs.resolve(path)? {
            Node::Dir => return Err(Errno::IsDir),
            _ if is_report(path) => return Err(Errno::ReadOnly),
            _ => {}
        }
        let doc = DocPath::parse(path).map_err(|e| self.fs.refuse(path, e))?;
        let read = self.fs.vmd()?.read(&doc, None);
        let head = read.map_err(|e| self.fs.refuse(path, e))?;
        let body = head.body.into_bytes();
        Ok(Draft::new(Some(head.rev.id), body, head.rev.at))
    }

    fn open_to_write(&self, id: NodeId) -> Result<Handle, Errno> {
        let path = self.fs.path(id)?;
        let mut writes = self.writes()?;
        let key = match writes.current.get(&path) {
            Some(&key) => {
                if !writes.at(&path).is_some_and(Draft::changed) {
                    let mut draft = self.draft_of_head(&path)?;
                    let open = writes.drafts.get_mut(&key).ok_or(Errno::Io)?;
                    draft.writers = open.draft.writers;
                    open.draft = draft;
                }
                key
            }
            None => {
                let draft = self.draft_of_head(&path)?;
                self.attach(&mut writes, path, draft)
            }
        };
        let open = writes.drafts.get_mut(&key).ok_or(Errno::Io)?;
        open.draft.writers += 1;
        let fh = self.handle();
        writes.handles.insert(fh, (id, key));
        Ok(Handle(fh))
    }

    /// Makes `draft` the one `path` shows.
    pub(crate) fn attach(&self, writes: &mut Writes, path: String, draft: Draft) -> u64 {
        let key = self.handle();
        writes.current.insert(path.clone(), key);
        writes.drafts.insert(key, Open { path, draft });
        key
    }

    /// Takes the draft `key` off its path once its content is kept elsewhere.
    fn detach(&self, writes: &mut Writes, key: u64) {
        let Some(open) = writes.drafts.get(&key) else {
            return;
        };
        if writes.current.get(&open.path) == Some(&key) {
            writes.current.remove(&open.path);
            let mut overlay = self.fs.overlay();
            overlay.files.remove(&open.path);
            overlay.aside.remove(&open.path);
        }
    }

    /// Commits the draft behind `fh`. With `last_word`, nothing more is expected
    /// from the writer, so a refused save is put aside now.
    fn save(&self, id: NodeId, fh: Handle, last_word: bool) -> Result<(), Errno> {
        let mut writes = self.writes()?;
        let key = writes.key(id, fh)?;
        let Writes {
            drafts, rejected, ..
        } = &mut *writes;
        let open = drafts.get_mut(&key).ok_or(Errno::BadHandle)?;
        // Closing an emptied file is usually half a save; see `HOLD_MS`.
        if last_word && open.draft.emptied() {
            open.draft.held.get_or_insert((self.clock)());
            return Ok(());
        }
        let result = self.commit(rejected, &open.path, &mut open.draft);
        if last_word && result.is_err() {
            self.settle(rejected, &open.path, &mut open.draft);
        }
        if result.is_err() && open.draft.kept_elsewhere() {
            self.detach(&mut writes, key);
        }
        result
    }

    /// The unsaved content of `id` and when it changed, if it has any.
    fn unsaved(&self, id: NodeId) -> Result<Option<Unsaved>, Errno> {
        let path = self.fs.path(id)?;
        let writes = self.writes()?;
        let draft = writes.at(&path).filter(|d| d.changed());
        Ok(draft.map(|d| (Arc::from(d.body.as_slice()), d.modified)))
    }

    /// `attr` as this filesystem shows it: writable outside the reports, with
    /// drafts in place.
    fn shown(&self, id: NodeId, mut attr: Attr) -> Result<Attr, Errno> {
        if is_report(&self.fs.path(id)?) {
            return Ok(attr);
        }
        if attr.kind == NodeKind::Dir {
            attr.perm = 0o755;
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

    /// The path of `name` in directory `parent`, for a change there.
    pub(crate) fn child(&self, parent: NodeId, name: Name<'_>) -> Result<String, Errno> {
        let parent = self.fs.path(parent)?;
        if !matches!(self.fs.resolve(&parent)?, Node::Dir) {
            return Err(Errno::NotDir);
        }
        let name = std::str::from_utf8(name.as_bytes()).map_err(|_| Errno::Inval)?;
        let path = tree::join(&parent, name);
        if is_report(&path) {
            return Err(Errno::ReadOnly);
        }
        DocPath::parse(&path).map_err(|_| Errno::Inval)?;
        Ok(path)
    }

    /// Whether nothing is at `path`.
    pub(crate) fn vacant(&self, writes: &Writes, path: &str) -> Result<bool, Errno> {
        if writes.current.contains_key(path) {
            return Ok(false);
        }
        match self.fs.resolve(path) {
            Ok(_) => Ok(false),
            Err(Errno::NoEnt) => Ok(true),
            Err(e) => Err(e),
        }
    }
}

impl<D, R> Drop for WritableVmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    fn drop(&mut self) {
        self.save_leftovers();
    }
}

impl<D, R> Filesystem for WritableVmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        self.flush_held();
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
        self.flush_held();
        self.fs.readdir(dir, cookie, verifier, sink)
    }

    fn open(&self, id: NodeId, flags: OpenFlags) -> Result<Handle, Errno> {
        if !flags.write {
            self.flush_held();
        }
        if flags.write {
            return self.open_to_write(id);
        }
        let Some((body, _)) = self.unsaved(id)? else {
            return self.fs.open(id, flags);
        };
        let fh = self.handle();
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
        let Some((_, key)) = writes.handles.remove(&fh.0) else {
            drop(writes);
            self.fs.release(id, fh);
            return;
        };
        let Writes {
            drafts, rejected, ..
        } = &mut *writes;
        let Some(open) = drafts.get_mut(&key) else {
            return;
        };
        open.draft.writers = open.draft.writers.saturating_sub(1);
        if open.draft.writers > 0 {
            return;
        }
        // A scratch file lives in its draft until unmount.
        if !open.draft.gone && open.draft.is_scratch(&open.path) {
            return;
        }
        // An emptied file waits for the write that follows, or for `flush_held`.
        if open.draft.emptied() {
            open.draft.held.get_or_insert((self.clock)());
            return;
        }
        // The lock is still held, so no new writer takes a base before this lands.
        self.settle(rejected, &open.path, &mut open.draft);
        self.detach(&mut writes, key);
        writes.drafts.remove(&key);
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
        let open = writes.open(id, fh)?;
        let end = offset.checked_add(data.len() as u64);
        // An offset that cannot be added is as much a size the draft cannot hold.
        let end = end.ok_or(Errno::FileTooLarge).and_then(sized);
        if let Err(e) = end {
            open.draft.too_large = true;
            self.journal_op(open, &Op::TooLarge);
            return Err(e);
        }
        let end = end?;
        if data.is_empty() {
            return Ok(0);
        }
        let draft = &mut open.draft;
        if draft.body.len() < end {
            draft.body.resize(end, 0);
        }
        draft.body[end - data.len()..end].copy_from_slice(data);
        draft.modified = (self.clock)();
        draft.held = None;
        draft.touched = true;
        self.journal_op(open, &Op::Write(offset, data));
        Ok(data.len())
    }

    fn set_len(&self, id: NodeId, fh: Handle, len: u64) -> Result<(), Errno> {
        let mut writes = self.writes()?;
        let open = writes.open(id, fh)?;
        let size = sized(len);
        let Ok(size) = size else {
            open.draft.too_large = true;
            self.journal_op(open, &Op::TooLarge);
            return size.map(drop);
        };
        let draft = &mut open.draft;
        draft.body.resize(size, 0);
        // Starting over: what an earlier refused write left is gone.
        draft.too_large &= size != 0;
        draft.modified = (self.clock)();
        draft.held = None;
        draft.touched = true;
        self.journal_op(open, &Op::Len(len));
        Ok(())
    }

    fn flush(&self, id: NodeId, fh: Handle) -> Result<(), Errno> {
        self.save(id, fh, false)
    }

    fn finish(&self, id: NodeId, fh: Handle) -> Result<(), Errno> {
        self.save(id, fh, true)
    }

    fn mkdir(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        self.make_directory(parent, name)
    }

    fn unlink(&self, parent: NodeId, name: Name<'_>) -> Result<(), Errno> {
        self.remove_file(parent, name)
    }

    fn rmdir(&self, parent: NodeId, name: Name<'_>) -> Result<(), Errno> {
        self.remove_directory(parent, name)
    }

    fn rename(
        &self,
        parent: NodeId,
        name: Name<'_>,
        new_parent: NodeId,
        new_name: Name<'_>,
        replace: bool,
    ) -> Result<(), Errno> {
        self.rename_entry(parent, name, new_parent, new_name, replace)
    }

    fn len(&self, id: NodeId, fh: Handle) -> Result<u64, Errno> {
        Ok(self.writes()?.draft(id, fh)?.body.len() as u64)
    }

    fn create(&self, parent: NodeId, name: Name<'_>) -> Result<(Entry, Handle), Errno> {
        let mut writes = self.writes()?;
        let path = self.child(parent, name)?;
        if !self.vacant(&writes, &path)? {
            return Err(Errno::Exists);
        }
        let now = (self.clock)();
        // A document set aside under another name is continued by this file.
        let aside = self.fs.overlay().aside.get(&path).cloned();
        let mut draft = match aside {
            Some(a) => {
                let mut draft = Draft::new(Some(a.base), a.body, now);
                draft.body.clear();
                draft
            }
            None => Draft::new(None, Vec::new(), now),
        };
        if draft.base.is_none() && names::is_scratch(&path) {
            draft.born = Some(self.born(&path)?);
        }
        draft.writers = 1;
        let key = self.attach(&mut writes, path.clone(), draft);
        self.fs.overlay().files.insert(path.clone());
        let id = self.fs.nodes()?.lookup(path);
        let fh = self.handle();
        writes.handles.insert(fh, (id, key));
        let mut new = attr(&Node::File {
            content: Arc::from([]),
            at: now,
        });
        new.perm = 0o644;
        let entry = Entry {
            id,
            generation: 0,
            attr: new,
            ttl: Ttl::ZERO,
        };
        Ok((entry, Handle(fh)))
    }
}
