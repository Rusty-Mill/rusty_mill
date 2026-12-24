//! Failure and concurrency behaviour of placing staged files and removing
//! shared directories, against a backend that can be told to misbehave. No
//! live mount: the backend wraps a passthrough over a temp folder.

use std::fs;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::thread;

use rusty_fuse::{
    Attr, Cookie, DirSink, Entry, Errno, Filesystem, Handle, Name, NodeId, OpenFlags, Verifier,
    Writable,
};
use rusty_fuse_passthrough::PassthroughFs;
use rusty_fuse_union::{Placement, UnionFs};
use tempfile::TempDir;

/// A passthrough that can write short, refuse `rmdir`, fail `lookup`, pause
/// `create`, and count the lookup references it has outstanding.
struct Hooked {
    inner: PassthroughFs,
    short_write: AtomicBool,
    rmdir_calls: AtomicU32,
    fail_lookup: AtomicBool,
    /// Lookup references handed out minus forgotten.
    refs: AtomicI64,
    /// Sent when `create` is reached; `create` then waits on `gate`.
    entered: Mutex<Option<Sender<()>>>,
    gate: Mutex<Option<Receiver<()>>>,
}

impl Hooked {
    fn new(dir: &TempDir) -> Self {
        Self {
            inner: PassthroughFs::new(dir.path()).expect("mirror").writable(),
            short_write: AtomicBool::new(false),
            rmdir_calls: AtomicU32::new(0),
            fail_lookup: AtomicBool::new(false),
            refs: AtomicI64::new(0),
            entered: Mutex::new(None),
            gate: Mutex::new(None),
        }
    }

    /// Makes the next `create` announce itself and wait; returns the other ends.
    fn pause_next_create(&self) -> (Receiver<()>, Sender<()>) {
        let (entered_tx, entered_rx) = channel();
        let (gate_tx, gate_rx) = channel();
        *self.entered.lock().expect("lock") = Some(entered_tx);
        *self.gate.lock().expect("lock") = Some(gate_rx);
        (entered_rx, gate_tx)
    }
}

impl Filesystem for Hooked {
    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        if self.fail_lookup.load(Ordering::SeqCst) {
            return Err(Errno::Io);
        }
        let entry = self.inner.lookup(parent, name)?;
        self.refs.fetch_add(1, Ordering::SeqCst);
        Ok(entry)
    }
    fn getattr(&self, id: NodeId) -> Result<Attr, Errno> {
        self.inner.getattr(id)
    }
    fn readdir(
        &self,
        dir: NodeId,
        cookie: Cookie,
        verifier: Verifier,
        sink: &mut dyn DirSink,
    ) -> Result<Verifier, Errno> {
        self.inner.readdir(dir, cookie, verifier, sink)
    }
    fn open(&self, id: NodeId, flags: OpenFlags) -> Result<Handle, Errno> {
        self.inner.open(id, flags)
    }
    fn read(&self, id: NodeId, fh: Handle, offset: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        self.inner.read(id, fh, offset, buf)
    }
    fn release(&self, id: NodeId, fh: Handle) {
        self.inner.release(id, fh);
    }
    fn forget(&self, id: NodeId, nlookup: u64) {
        self.refs
            .fetch_sub(i64::try_from(nlookup).expect("small"), Ordering::SeqCst);
        self.inner.forget(id, nlookup);
    }
}

impl Writable for Hooked {
    fn write(&self, id: NodeId, fh: Handle, offset: u64, data: &[u8]) -> Result<usize, Errno> {
        if self.short_write.load(Ordering::SeqCst) && data.len() > 1 {
            let half = data.len() / 2;
            return self.inner.write(id, fh, offset, &data[..half]);
        }
        self.inner.write(id, fh, offset, data)
    }
    fn set_len(&self, id: NodeId, fh: Handle, len: u64) -> Result<(), Errno> {
        self.inner.set_len(id, fh, len)
    }
    fn flush(&self, id: NodeId, fh: Handle) -> Result<(), Errno> {
        self.inner.flush(id, fh)
    }
    fn create(&self, parent: NodeId, name: Name<'_>) -> Result<(Entry, Handle), Errno> {
        let entered = self.entered.lock().expect("lock").take();
        if let Some(entered) = entered {
            entered.send(()).expect("test is listening");
            let gate = self.gate.lock().expect("lock").take();
            gate.expect("gate set with entered")
                .recv()
                .expect("test opens the gate");
        }
        let made = self.inner.create(parent, name)?;
        self.refs.fetch_add(1, Ordering::SeqCst);
        Ok(made)
    }
    fn unlink(&self, parent: NodeId, name: Name<'_>) -> Result<(), Errno> {
        self.inner.unlink(parent, name)
    }
    fn rmdir(&self, _parent: NodeId, _name: Name<'_>) -> Result<(), Errno> {
        self.rmdir_calls.fetch_add(1, Ordering::SeqCst);
        // Were the union to try, the second removal of a pair would fail here.
        Err(Errno::Io)
    }
}

fn name(s: &str) -> Name<'_> {
    Name::try_from(s).expect("valid test name")
}

fn union() -> (TempDir, TempDir, UnionFs<Hooked, Hooked>) {
    let (real, virt) = (TempDir::new().expect("temp"), TempDir::new().expect("temp"));
    let fs = UnionFs::new(Hooked::new(&real), Hooked::new(&virt));
    (real, virt, fs)
}

/// Stages `n.md` holding `content` and closes it.
fn stage(fs: &UnionFs<Hooked, Hooked>, content: &[u8]) -> NodeId {
    stage_as(fs, "n.md", content)
}

fn stage_as(fs: &UnionFs<Hooked, Hooked>, file: &str, content: &[u8]) -> NodeId {
    let (entry, fh) = fs.create(NodeId::ROOT, name(file)).expect("create");
    assert_eq!(fs.write(entry.id, fh, 0, content), Ok(content.len()));
    fs.release(entry.id, fh);
    entry.id
}

fn staged_bytes(fs: &UnionFs<Hooked, Hooked>, id: NodeId) -> Vec<u8> {
    let mut buf = vec![0u8; 64];
    let n = fs.read(id, Handle::NONE, 0, &mut buf).expect("read staged");
    buf.truncate(n);
    buf
}

#[test]
fn a_short_write_fails_the_placement_and_keeps_the_staged_content() {
    let (real, _virt, fs) = union();
    let id = stage(&fs, b"precious words");
    fs.real_side().short_write.store(true, Ordering::SeqCst);
    assert_eq!(fs.decide(id, Placement::Real), Err(Errno::Io));
    assert!(
        !real.path().join("n.md").exists(),
        "the half-made file is removed"
    );
    assert_eq!(fs.pending().expect("pending").len(), 1, "still staged");
    assert_eq!(staged_bytes(&fs, id), b"precious words");

    fs.real_side().short_write.store(false, Ordering::SeqCst);
    assert_eq!(
        fs.decide(id, Placement::Real),
        Ok(()),
        "recoverable: placing again works"
    );
    assert_eq!(
        fs::read(real.path().join("n.md")).expect("host"),
        b"precious words"
    );
    assert!(fs.pending().expect("pending").is_empty());
}

#[test]
fn nothing_changes_a_staged_file_while_its_placement_runs() {
    let (real, _virt, fs) = union();
    let id = stage(&fs, b"v1");
    let (entered, gate) = fs.real_side().pause_next_create();
    thread::scope(|scope| {
        let placing = scope.spawn(|| fs.decide(id, Placement::Real));
        entered.recv().expect("placement reached the backend");

        assert_eq!(
            fs.decide(id, Placement::Real),
            Err(Errno::Conflict),
            "second decision"
        );
        assert_eq!(
            fs.decide(id, Placement::Virtual),
            Err(Errno::Conflict),
            "other side"
        );
        assert_eq!(
            fs.open(id, OpenFlags::WRITE),
            Err(Errno::Conflict),
            "reopen"
        );
        assert_eq!(
            fs.write(id, Handle::NONE, 0, b"v2"),
            Err(Errno::Conflict),
            "write"
        );
        assert_eq!(
            fs.set_len(id, Handle::NONE, 0),
            Err(Errno::Conflict),
            "truncate"
        );
        assert_eq!(
            fs.unlink(NodeId::ROOT, name("n.md")),
            Err(Errno::Conflict),
            "removal"
        );
        assert_eq!(
            staged_bytes(&fs, id),
            b"v1",
            "reads still see the staged version"
        );

        gate.send(()).expect("open the gate");
        assert_eq!(placing.join().expect("placement thread"), Ok(()));
    });
    assert_eq!(fs::read(real.path().join("n.md")).expect("host"), b"v1");
    assert_eq!(
        fs.write(id, Handle::NONE, 0, b"v3").map(|_| ()),
        Err(Errno::BadHandle)
    );
}

#[test]
fn a_failed_placement_releases_the_reservation() {
    let (real, _virt, fs) = union();
    let id = stage(&fs, b"keep");
    fs::write(real.path().join("n.md"), "in the way").expect("write");
    assert_eq!(fs.decide(id, Placement::Real), Err(Errno::Exists));
    let fh = fs
        .open(id, OpenFlags::WRITE)
        .expect("the staged file is open to change again");
    assert_eq!(fs.write(id, fh, 4, b"er"), Ok(2));
    fs.release(id, fh);
    assert_eq!(staged_bytes(&fs, id), b"keeper");
}

#[test]
fn a_directory_on_both_sides_is_not_removed_even_when_empty() {
    let (real, virt, fs) = union();
    fs::create_dir(real.path().join("e")).expect("mkdir");
    fs::create_dir(virt.path().join("e")).expect("mkdir");
    assert_eq!(fs.rmdir(NodeId::ROOT, name("e")), Err(Errno::NotSupported));
    assert!(real.path().join("e").is_dir() && virt.path().join("e").is_dir());
    assert_eq!(
        fs.real_side().rmdir_calls.load(Ordering::SeqCst),
        0,
        "no half removed"
    );
    assert_eq!(fs.virt_side().rmdir_calls.load(Ordering::SeqCst), 0);
}

fn refs(fs: &Hooked) -> i64 {
    fs.refs.load(Ordering::SeqCst)
}

#[test]
fn a_failed_reference_hand_over_rolls_back_and_a_retry_succeeds() {
    let (real, _virt, fs) = union();
    let id = stage(&fs, b"content");
    let looked = fs
        .lookup(NodeId::ROOT, name("n.md"))
        .expect("lookup the staged file");
    assert_eq!(looked.id, id, "two union references now");

    fs.real_side().fail_lookup.store(true, Ordering::SeqCst);
    assert_eq!(fs.decide(id, Placement::Real), Err(Errno::Io));
    assert!(
        !real.path().join("n.md").exists(),
        "the destination is rolled back"
    );
    assert_eq!(refs(fs.real_side()), 0, "every inner reference given back");
    assert_eq!(fs.pending().expect("pending").len(), 1, "still staged");
    assert_eq!(staged_bytes(&fs, id), b"content");

    fs.real_side().fail_lookup.store(false, Ordering::SeqCst);
    assert_eq!(
        fs.decide(id, Placement::Real),
        Ok(()),
        "a retry is not blocked by Exists"
    );
    assert_eq!(
        refs(fs.real_side()),
        2,
        "one inner reference per union reference"
    );
    fs.forget(id, 2);
    assert_eq!(refs(fs.real_side()), 0, "and they balance");
}

#[test]
fn a_lookup_during_placement_keeps_the_references_balanced() {
    let (real, _virt, fs) = union();
    let id = stage(&fs, b"v1");
    let (entered, gate) = fs.real_side().pause_next_create();
    thread::scope(|scope| {
        let placing = scope.spawn(|| fs.decide(id, Placement::Real));
        entered.recv().expect("placement reached the backend");
        let looked = fs
            .lookup(NodeId::ROOT, name("n.md"))
            .expect("lookup while placing");
        assert_eq!(looked.id, id);
        gate.send(()).expect("open the gate");
        assert_eq!(placing.join().expect("placement thread"), Ok(()));
    });
    // Created once and looked up once: two union references, two inner ones.
    assert_eq!(refs(fs.real_side()), 2);
    let after = fs
        .lookup(NodeId::ROOT, name("n.md"))
        .expect("lookup after placement");
    assert_eq!(after.id, id, "the same node, now backed by the real file");
    assert_eq!(refs(fs.real_side()), 3);
    fs.forget(id, 3);
    assert_eq!(refs(fs.real_side()), 0);
    assert!(real.path().join("n.md").exists());
}

#[test]
fn drain_ignores_a_file_placed_by_someone_else_while_it_runs() {
    let (real, _virt, fs) = union();
    let (a, b) = (stage_as(&fs, "a.md", b"A"), stage_as(&fs, "b.md", b"B"));
    let (entered, gate) = fs.real_side().pause_next_create();
    thread::scope(|scope| {
        let draining = scope.spawn(|| fs.drain(Placement::Real));
        entered.recv().expect("drain reached the backend");
        // One of the two is being placed (Conflict); place the other ourselves,
        // so drain's snapshot entry for it is gone when it gets there.
        let results = [fs.decide(a, Placement::Real), fs.decide(b, Placement::Real)];
        assert_eq!(
            results.iter().filter(|r| **r == Ok(())).count(),
            1,
            "{results:?}"
        );
        gate.send(()).expect("open the gate");
        assert_eq!(draining.join().expect("drain thread"), Ok(()));
    });
    assert_eq!(fs::read(real.path().join("a.md")).expect("host"), b"A");
    assert_eq!(fs::read(real.path().join("b.md")).expect("host"), b"B");
}

#[test]
fn drain_reports_a_file_staged_while_it_runs() {
    let (real, _virt, fs) = union();
    stage_as(&fs, "a.md", b"A");
    let (entered, gate) = fs.real_side().pause_next_create();
    thread::scope(|scope| {
        let draining = scope.spawn(|| fs.drain(Placement::Real));
        entered.recv().expect("drain reached the backend");
        let late = stage_as(&fs, "late.md", b"LATE");
        gate.send(()).expect("open the gate");
        let left = draining
            .join()
            .expect("drain thread")
            .expect_err("late file is left");
        assert_eq!(left.files.len(), 1);
        assert_eq!(left.files[0].id, late);
        assert_eq!(staged_bytes(&fs, late), b"LATE", "content kept");
    });
    assert!(real.path().join("a.md").exists());
    assert!(!real.path().join("late.md").exists());
}
