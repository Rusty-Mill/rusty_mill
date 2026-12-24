//! A killed mount keeps its drafts: the journal files a dead process leaves are
//! replayed by the next mount through the ordinary save (card #1954).

use std::path::{Path, PathBuf};

use rusty_fuse::{Filesystem, Handle, Name, NodeId, OpenFlags, Writable};
use rusty_vmd::{DocPath, DocStore, Document, Error, MemStore, Move, Rev, RevId, Ts, Vmd};
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};

use crate::{Kept, VmdFs, WritableVmdFs};

type Mount = WritableVmdFs<SqliteStore, SqliteReports>;

struct Fx {
    dir: tempfile::TempDir,
}

impl Fx {
    fn new() -> Self {
        let fx = Self {
            dir: tempfile::tempdir().expect("temp dir"),
        };
        let mut store = fx.store();
        let path = DocPath::parse("n/a.md").expect("path");
        store.write(&path, "saved", None, 1).expect("seed");
        fx
    }

    fn db(&self) -> PathBuf {
        self.dir.path().join("docs.db")
    }

    fn journal(&self) -> PathBuf {
        self.dir.path().join("journal")
    }

    fn store(&self) -> SqliteStore {
        SqliteStore::open(self.db()).expect("open")
    }

    /// A mount with the journal, whose clock is at `t`.
    fn mount(&self, t: u64) -> Mount {
        let vmd = Vmd::new(
            self.store(),
            SqliteReports::open_in_memory().expect("reports"),
        );
        VmdFs::writable(vmd, move || t, self.dir.path().join("recovery"))
            .with_journal(self.journal())
    }

    fn head(&self, path: &str) -> (usize, String) {
        let store = self.store();
        let path = DocPath::parse(path).expect("path");
        let revs = store.history(&path).expect("history").len();
        (revs, store.read(&path, None).expect("head").body)
    }

    fn listed(&self) -> Vec<String> {
        let all = self.store().list("").expect("list");
        all.iter().map(ToString::to_string).collect()
    }

    fn journals(&self) -> usize {
        std::fs::read_dir(self.journal()).map_or(0, Iterator::count)
    }
}

/// What a killed process leaves: its journal files stay and unlock, and
/// nothing is saved.
fn kill(fs: Mount) {
    {
        let mut writes = fs.writes_even_if_poisoned();
        for open in writes.drafts.values_mut() {
            if let Some(journal) = &mut open.draft.journal {
                journal.keep();
            }
        }
        writes.drafts.clear();
        writes.current.clear();
    }
    drop(fs);
}

fn name(n: &str) -> Name<'_> {
    Name::try_from(n).expect("name")
}

fn walk(fs: &Mount, path: &str) -> NodeId {
    let mut id = NodeId::ROOT;
    for part in path.split('/') {
        id = fs.lookup(id, name(part)).expect("lookup").id;
    }
    id
}

/// Opens `path`, replaces its content with `body` and leaves it open.
fn edit(fs: &Mount, path: &str, body: &[u8]) -> (NodeId, Handle) {
    let id = walk(fs, path);
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.set_len(id, fh, 0).expect("truncate");
    fs.write(id, fh, 0, body).expect("write");
    (id, fh)
}

fn has_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut d| d.next().is_some())
}

#[test]
fn a_draft_killed_mid_edit_is_stored_at_the_next_start() {
    let fx = Fx::new();
    let fs = fx.mount(5_000);
    let (id, fh) = edit(&fs, "n/a.md", b"first half");
    fs.write(id, fh, 10, b", second half").expect("write");
    assert_eq!(fx.journals(), 1);
    kill(fs);
    assert_eq!(fx.head("n/a.md"), (1, "saved".into()), "nothing was saved");

    let fs = fx.mount(6_000);
    assert_eq!(fs.recover_drafts().expect("recover"), 1);
    assert_eq!(fx.head("n/a.md"), (2, "first half, second half".into()));
    assert_eq!(fx.journals(), 0, "the journal is spent");
    assert!(fs.rejected().is_empty());
    assert_eq!(fs.recover_drafts().expect("again"), 0);
}

#[test]
fn a_draft_whose_document_changed_meanwhile_becomes_a_conflict_copy() {
    let fx = Fx::new();
    let fs = fx.mount(5_000);
    edit(&fs, "n/a.md", b"mine");
    kill(fs);
    let mut store = fx.store();
    let path = DocPath::parse("n/a.md").expect("path");
    let head = store.read(&path, None).expect("head").rev.id;
    store.write(&path, "theirs", Some(head), 2).expect("write");

    let fs = fx.mount(6_000);
    assert_eq!(fs.recover_drafts().expect("recover"), 1);
    assert_eq!(fx.head("n/a.md"), (2, "theirs".into()));
    let copy = "n/a (conflict, 1970-01-01 00-00-06 UTC).md";
    assert_eq!(fx.head(copy), (1, "mine".into()));
    assert!(matches!(&fs.rejected()[0].kept, Kept::Copy(c) if c == copy));
    assert_eq!(fx.journals(), 0);
}

#[test]
fn a_new_file_killed_before_it_was_stored_is_stored() {
    let fx = Fx::new();
    let fs = fx.mount(5_000);
    let dir = walk(&fs, "n");
    let (entry, fh) = fs.create(dir, name("new.md")).expect("create");
    fs.write(entry.id, fh, 0, b"typed").expect("write");
    kill(fs);
    assert_eq!(fx.listed(), ["n/a.md"]);

    let fs = fx.mount(6_000);
    assert_eq!(fs.recover_drafts().expect("recover"), 1);
    assert_eq!(fx.head("n/new.md"), (1, "typed".into()));
}

#[test]
fn a_clean_save_or_unmount_leaves_no_journal() {
    let fx = Fx::new();
    let fs = fx.mount(5_000);
    let (id, fh) = edit(&fs, "n/a.md", b"one");
    assert_eq!(fx.journals(), 1);
    fs.flush(id, fh).expect("flush");
    assert_eq!(fx.journals(), 0, "saved");
    fs.write(id, fh, 3, b" two").expect("write");
    assert_eq!(fx.journals(), 1, "dirty again");
    drop(fs);
    assert_eq!(fx.head("n/a.md"), (3, "one two".into()));
    assert_eq!(fx.journals(), 0, "unmount stored it");
}

#[test]
fn a_journal_that_a_live_mount_holds_is_not_replayed() {
    let fx = Fx::new();
    let live = fx.mount(5_000);
    edit(&live, "n/a.md", b"in progress");
    let other = fx.mount(6_000);
    assert_eq!(other.recover_drafts().expect("recover"), 0);
    assert_eq!(fx.head("n/a.md"), (1, "saved".into()));
    assert_eq!(fx.journals(), 1);
}

#[test]
fn a_file_emptied_and_killed_keeps_its_content() {
    let fx = Fx::new();
    let fs = fx.mount(5_000);
    let id = walk(&fs, "n/a.md");
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.set_len(id, fh, 0).expect("truncate");
    kill(fs);
    let fs = fx.mount(6_000);
    assert_eq!(fs.recover_drafts().expect("recover"), 1);
    assert_eq!(fx.head("n/a.md"), (1, "saved".into()));
    assert_eq!(fx.journals(), 0);
}

#[test]
fn a_scratch_file_is_not_journaled() {
    let fx = Fx::new();
    let fs = fx.mount(5_000);
    let dir = walk(&fs, "n");
    let (entry, fh) = fs.create(dir, name(".a.md.swp")).expect("create");
    fs.write(entry.id, fh, 0, b"swap").expect("write");
    assert!(!has_files(&fx.journal()));
}

#[test]
fn without_a_journal_nothing_is_written_or_replayed() {
    let fx = Fx::new();
    let vmd = Vmd::new(
        fx.store(),
        SqliteReports::open_in_memory().expect("reports"),
    );
    let fs = VmdFs::writable(vmd, || 5_000, fx.dir.path().join("recovery"));
    edit(&fs, "n/a.md", b"x");
    assert!(!fx.journal().exists());
    assert_eq!(fs.recover_drafts().expect("recover"), 0);
}

#[test]
fn writes_to_a_deleted_file_are_not_journaled() {
    let fx = Fx::new();
    let fs = fx.mount(5_000);
    let dir = walk(&fs, "n");
    let (entry, fh) = fs.create(dir, name("new.md")).expect("create");
    fs.write(entry.id, fh, 0, b"before").expect("write");
    assert_eq!(fx.journals(), 1);
    fs.unlink(dir, name("new.md")).expect("unlink");
    assert_eq!(fx.journals(), 0, "delete removes it");
    fs.write(entry.id, fh, 6, b" after")
        .expect("write to the open handle");
    assert_eq!(fx.journals(), 0, "and it stays removed");
    kill(fs);
    let fs = fx.mount(6_000);
    assert_eq!(fs.recover_drafts().expect("recover"), 0);
    assert_eq!(fx.listed(), ["n/a.md"]);
}

#[test]
fn an_unreadable_entry_does_not_cost_the_journals_found_before_it() {
    let fx = Fx::new();
    let fs = fx.mount(5_000);
    edit(&fs, "n/a.md", b"keep me");
    kill(fs);
    // A directory named like a journal cannot be opened for writing.
    std::fs::create_dir(fx.journal().join("zzz.draft")).expect("dir");
    let fs = fx.mount(6_000);
    assert_eq!(fs.recover_drafts().expect("recover"), 1);
    assert_eq!(fx.head("n/a.md"), (2, "keep me".into()));
}

/// A store whose writes can be switched off.
struct Flaky(MemStore, std::sync::Arc<std::sync::atomic::AtomicBool>);

impl DocStore for Flaky {
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error> {
        self.0.list(prefix)
    }
    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error> {
        self.0.read(path, ts)
    }
    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        if self.1.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(Error::Io("disk full".into()));
        }
        self.0.write(path, body, base, now)
    }
    fn history(&self, path: &DocPath) -> Result<Vec<Rev>, Error> {
        self.0.history(path)
    }
    fn delete(&mut self, path: &DocPath, base: RevId, now: Ts) -> Result<(), Error> {
        self.0.delete(path, base, now)
    }
    fn move_all(&mut self, moves: &[Move], now: Ts) -> Result<Vec<Rev>, Error> {
        self.0.move_all(moves, now)
    }
}

/// A mount whose store fails writes (while the flag is set) and whose
/// recovery folder cannot be made, with one draft of `a.md` stranded.
fn stranded() -> (Fx, Mount2, std::sync::Arc<std::sync::atomic::AtomicBool>) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let fx = Fx::new();
    // A file where the recovery folder should be: it cannot be created.
    std::fs::write(fx.dir.path().join("recovery"), b"in the way").expect("block");
    let broken = Arc::new(AtomicBool::new(false));
    let mut mem = MemStore::new();
    let path = DocPath::parse("a.md").expect("path");
    mem.write(&path, "saved", None, 1).expect("seed");
    let vmd = Vmd::new(Flaky(mem, broken.clone()), MemStore::new());
    let fs =
        VmdFs::writable(vmd, || 5_000, fx.dir.path().join("recovery")).with_journal(fx.journal());
    let id = fs.lookup(NodeId::ROOT, name("a.md")).expect("lookup").id;
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.write(id, fh, 0, b"precious").expect("write");
    broken.store(true, Ordering::Relaxed);
    fs.release(id, fh);
    broken.store(false, Ordering::Relaxed);
    (fx, fs, broken)
}

type Mount2 = WritableVmdFs<Flaky, MemStore>;

#[test]
fn content_written_nowhere_stays_journaled_and_locked_until_the_next_mount() {
    let (fx, fs, _) = stranded();
    assert!(matches!(&fs.rejected()[0].kept, Kept::Memory(_)));
    assert_eq!(fx.journals(), 1, "the last copy");
    let other = fx.mount(6_000);
    assert_eq!(other.recover_drafts().expect("recover"), 0, "still locked");
    drop(fs);
    assert_eq!(fx.journals(), 1, "left for the next start");
    assert_eq!(other.recover_drafts().expect("recover"), 1);
}

#[test]
fn a_later_save_or_delete_of_the_path_removes_the_stranded_journal() {
    let (fx, fs, _) = stranded();
    let id = fs.lookup(NodeId::ROOT, name("a.md")).expect("lookup").id;
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.set_len(id, fh, 0).expect("truncate");
    fs.write(id, fh, 0, b"newer").expect("write");
    assert_eq!(fx.journals(), 2, "the stranded one and the live draft");
    fs.flush(id, fh).expect("flush");
    assert_eq!(fx.journals(), 0, "saved: both are spent");
    drop(fs);

    // Writing the stored content back is a save too, though nothing changes.
    let (fx, fs, _) = stranded();
    let id = fs.lookup(NodeId::ROOT, name("a.md")).expect("lookup").id;
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.set_len(id, fh, 0).expect("truncate");
    fs.write(id, fh, 0, b"saved").expect("write");
    fs.flush(id, fh).expect("flush");
    assert_eq!(fx.journals(), 0, "the explicit save won");
    drop(fs);
    assert_eq!(fx.journals(), 0, "nothing left to resurrect");

    // Opening and closing without a write does not spend it.
    let (fx, fs, _) = stranded();
    let id = fs.lookup(NodeId::ROOT, name("a.md")).expect("lookup").id;
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.flush(id, fh).expect("flush");
    assert_eq!(fx.journals(), 1, "still the last copy");
    drop(fs);

    let (fx, fs, _) = stranded();
    fs.unlink(NodeId::ROOT, name("a.md")).expect("unlink");
    assert_eq!(fx.journals(), 0, "deleted");
}

#[test]
fn the_journal_folder_is_beside_the_recovery_folder_not_inside_it() {
    let fx = Fx::new();
    let vmd = Vmd::new(
        fx.store(),
        SqliteReports::open_in_memory().expect("reports"),
    );
    let recovery = fx.dir.path().join("docs.db.recovery");
    let fs = VmdFs::writable(vmd, || 5_000, &recovery).with_journal_beside_recovery();
    edit(&fs, "n/a.md", b"x");
    assert!(fx.dir.path().join("docs.db.recovery.journal").is_dir());
    assert!(!recovery.exists(), "nothing the health report would list");
}

#[test]
fn a_trailing_separator_gives_the_same_sibling() {
    use crate::journal_beside;
    let want = Path::new("/d/x.recovery.journal");
    assert_eq!(journal_beside(Path::new("/d/x.recovery")), want);
    assert_eq!(journal_beside(Path::new("/d/x.recovery/")), want);
    assert_eq!(
        journal_beside(Path::new("x.recovery/")),
        Path::new("x.recovery.journal")
    );
    assert_eq!(journal_beside(Path::new("/")), Path::new("/journal"));
}
