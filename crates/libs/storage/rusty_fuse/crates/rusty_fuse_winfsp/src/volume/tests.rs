//! `Volume` against `memfs` on every OS. Only the ignored Windows check mounts.

use rusty_fuse_conformance::{big_contents, MemFs, HELLO};
use std::time::{Duration, Instant};

use super::*;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn fixture() -> (Arc<MemFs>, Volume) {
    let fs = Arc::new(MemFs::with_fixture().expect("fixture loads"));
    (fs.clone(), Volume::new(fs))
}

fn name(text: &str) -> Name<'_> {
    Name::try_from(text).expect("valid test name")
}

/// Lists an open directory in pages of `page` entries, resuming by marker as WinFsp does.
fn list(volume: &Volume, context: u64, page: usize) -> Vec<String> {
    let mut names: Vec<Vec<u16>> = Vec::new();
    loop {
        let marker = names.last().cloned();
        let mut taken = 0;
        let done = volume
            .read_directory(context, marker.as_deref(), &mut |entry| {
                if taken == page {
                    return false;
                }
                taken += 1;
                names.push(entry.name().to_vec());
                true
            })
            .expect("read_directory");
        if done {
            return names.iter().map(|n| String::from_utf16_lossy(n)).collect();
        }
    }
}

#[test]
fn stat_reports_kind_size_and_id() {
    let (_, volume) = fixture();
    let root = volume.stat(&wide("\\")).expect("root").0;
    assert_eq!(root.file_attributes, ATTRIBUTE_DIRECTORY);
    assert_eq!(root.index_number, 1);
    let big = volume.stat(&wide("\\dir\\big.bin")).expect("big.bin").0;
    assert_eq!(big.file_attributes, ATTRIBUTE_ARCHIVE);
    assert_eq!(big.file_size, big_contents().len() as u64);
    assert_eq!(big.allocation_size % ALLOCATION_UNIT, 0);
    assert!(big.allocation_size >= big.file_size);
}

#[test]
fn a_missing_last_step_and_a_missing_parent_are_told_apart() {
    let (_, volume) = fixture();
    let status = |path: &str| volume.stat(&wide(path)).map(|_| ());
    assert_eq!(status("\\missing"), Err(ntstatus(Errno::NoEnt)));
    assert_eq!(status("\\missing\\x"), Err(STATUS_OBJECT_PATH_NOT_FOUND));
    assert_eq!(status("\\hello.txt\\x"), Err(STATUS_OBJECT_PATH_NOT_FOUND));
    assert_eq!(status("\\HELLO.TXT"), Err(ntstatus(Errno::NoEnt)));
    let long = format!("\\{}", "a".repeat(rusty_fuse::NAME_MAX + 1));
    assert_eq!(status(&long), Err(ntstatus(Errno::NameTooLong)));
    assert_eq!(status("\\."), Err(STATUS_OBJECT_NAME_INVALID));
}

#[test]
fn reads_report_end_of_file() {
    let (_, volume) = fixture();
    let (context, _) = volume
        .open(&wide("\\hello.txt"), 0, DATA_ACCESS)
        .expect("open");
    let mut buf = [0; 64];
    assert_eq!(volume.read(context, 0, &mut buf), Ok(HELLO.len()));
    assert_eq!(&buf[..HELLO.len()], HELLO);
    assert_eq!(volume.read(context, 7, &mut buf[..5]), Ok(5));
    assert_eq!(&buf[..5], &HELLO[7..12]);
    let end = HELLO.len() as u64;
    assert_eq!(volume.read(context, end, &mut buf), Err(STATUS_END_OF_FILE));
    assert_eq!(volume.read(context, end, &mut []), Ok(0));
}

#[test]
fn a_closed_or_unknown_context_is_a_bad_handle() {
    let (_, volume) = fixture();
    let (context, _) = volume
        .open(&wide("\\hello.txt"), 0, DATA_ACCESS)
        .expect("open");
    assert!(volume.info(context).is_ok());
    volume.close(context);
    volume.close(context);
    assert_eq!(volume.info(context), Err(ntstatus(Errno::BadHandle)));
    assert_eq!(
        volume.read(context, 0, &mut [0; 4]),
        Err(ntstatus(Errno::BadHandle))
    );
}

#[test]
fn close_all_drops_every_open() {
    let (_, volume) = fixture();
    let (file, _) = volume
        .open(&wide("\\hello.txt"), 0, DATA_ACCESS)
        .expect("open file");
    let (dir, _) = volume
        .open(&wide("\\dir"), 0, DATA_ACCESS)
        .expect("open dir");
    volume.close_all();
    assert_eq!(volume.info(file), Err(ntstatus(Errno::BadHandle)));
    assert_eq!(volume.info(dir), Err(ntstatus(Errno::BadHandle)));
}

#[test]
fn listings_are_sorted_resumable_and_dotted_below_the_root() {
    let (_, volume) = fixture();
    let (root, _) = volume.open(&wide("\\"), 0, DATA_ACCESS).expect("open root");
    assert_eq!(list(&volume, root, usize::MAX), ["dir", "hello.txt"]);
    let (dir, _) = volume
        .open(&wide("\\dir"), 0, DATA_ACCESS)
        .expect("open dir");
    let expected = [".", "..", "a.txt", "big.bin", "empty"];
    for page in [1, 2, usize::MAX] {
        assert_eq!(list(&volume, dir, page), expected, "page size {page}");
    }
}

#[test]
fn dot_entries_sort_before_names_that_start_below_them() {
    let (fs, volume) = fixture();
    let dir = fs.lookup(NodeId::ROOT, name("dir")).expect("dir").id;
    fs.add_file(dir, name("!bang"), Vec::new()).expect("add");
    let (context, _) = volume
        .open(&wide("\\dir"), 0, DATA_ACCESS)
        .expect("open dir");
    let expected = [".", "..", "!bang", "a.txt", "big.bin", "empty"];
    assert_eq!(list(&volume, context, 1), expected);
}

#[test]
fn a_restarted_listing_sees_changes_and_a_resumed_one_does_not() {
    let (fs, volume) = fixture();
    let (root, _) = volume.open(&wide("\\"), 0, DATA_ACCESS).expect("open root");
    assert_eq!(list(&volume, root, usize::MAX).len(), 2);
    fs.add_file(NodeId::ROOT, name("z"), Vec::new())
        .expect("add");
    let mut after = Vec::new();
    volume
        .read_directory(root, Some(&wide("hello.txt")), &mut |e| {
            after.push(e.name().to_vec());
            true
        })
        .expect("resume");
    assert!(after.is_empty(), "the snapshot is unchanged");
    assert_eq!(list(&volume, root, usize::MAX), ["dir", "hello.txt", "z"]);
}

#[test]
fn listing_a_file_is_not_a_directory() {
    let (_, volume) = fixture();
    let (file, _) = volume
        .open(&wide("\\hello.txt"), 0, DATA_ACCESS)
        .expect("open");
    let result = volume.read_directory(file, None, &mut |_| true);
    assert_eq!(result, Err(ntstatus(Errno::NotDir)));
}

#[test]
fn symlinks_and_names_windows_cannot_spell_are_left_out() {
    let (fs, volume) = fixture();
    fs.add_symlink(NodeId::ROOT, name("link"), b"hello.txt".to_vec())
        .expect("add link");
    fs.add_file(NodeId::ROOT, name("a:b"), Vec::new())
        .expect("add colon");
    fs.add_file(NodeId::ROOT, name("q?"), Vec::new())
        .expect("add question mark");
    let raw = Name::new(&[0xFF]).expect("port name");
    fs.add_file(NodeId::ROOT, raw, Vec::new())
        .expect("add non-WTF-8");
    assert!(volume.skipped().is_empty());
    let (root, _) = volume.open(&wide("\\"), 0, DATA_ACCESS).expect("open root");
    assert_eq!(list(&volume, root, usize::MAX), ["dir", "hello.txt"]);
    list(&volume, root, usize::MAX);
    let skipped: Vec<_> = volume.skipped().into_iter().map(|s| s.name).collect();
    let expected: [&[u8]; 4] = [b"a:b", b"link", b"q?", &[0xFF]];
    assert_eq!(skipped, expected, "each left-out entry is recorded once");
    assert_eq!(
        volume.stat(&wide("\\link")).map(|_| ()),
        Err(ntstatus(Errno::NoEnt))
    );
}

#[test]
fn names_win32_would_read_as_another_name_are_left_out() {
    let (fs, volume) = fixture();
    let out = [
        "a.", "b ", "only...", "NUL", "nul", "Con", "AUX", "PRN", "CONIN$", "conout$", "COM1",
        "lpt9", "COM¹",
    ];
    let kept = [
        ".hid", "...x", " lead", "nul.txt", "aux.md", "COM0", "COM10", "console", "LPT",
    ];
    for file in out.iter().chain(&kept) {
        fs.add_file(NodeId::ROOT, name(file), Vec::new())
            .expect("add file");
    }
    let (root, _) = volume.open(&wide("\\"), 0, DATA_ACCESS).expect("open root");
    let mut expected: Vec<String> = kept.iter().map(|n| (*n).to_owned()).collect();
    expected.extend(["dir".to_owned(), "hello.txt".to_owned()]);
    expected.sort_by_key(|n| n.encode_utf16().collect::<Vec<_>>());
    assert_eq!(list(&volume, root, usize::MAX), expected);
    let mut skipped: Vec<_> = volume.skipped().into_iter().map(|s| s.name).collect();
    skipped.sort();
    let mut left_out: Vec<_> = out.iter().map(|n| n.as_bytes().to_vec()).collect();
    left_out.sort();
    assert_eq!(skipped, left_out);
}

#[test]
fn the_backend_opens_a_file_only_for_data_access() {
    let fs = Arc::new(Counting {
        gate: Mutex::default(),
        hello_lookups: AtomicU64::default(),
        inner: MemFs::with_fixture().expect("fixture loads"),
        held: 0.into(),
        open: 0.into(),
        ttl: Ttl::ZERO,
        watch: Mutex::new(Watch::Quiet),
    });
    let volume = Volume::new(fs.clone());
    for access in [0, 0x80, 0x0012_0080] {
        let (context, _) = volume
            .open(&wide("\\hello.txt"), 0, access)
            .expect("open for information");
        assert_eq!(fs.open.load(Ordering::SeqCst), 0, "{access:#x}");
        volume.close(context);
        assert_eq!(fs.open.load(Ordering::SeqCst), 0, "nothing to release");
    }
    for access in [0x1, 0x20, 0x0012_0089] {
        let (context, _) = volume
            .open(&wide("\\hello.txt"), 0, access)
            .expect("open for data");
        assert_eq!(fs.open.load(Ordering::SeqCst), 1, "{access:#x}");
        volume.close(context);
        assert_eq!(fs.open.load(Ordering::SeqCst), 0);
    }
    assert_eq!(fs.held.load(Ordering::SeqCst), 0);
}

fn watched() -> (Arc<Counting>, Volume) {
    let fs = Arc::new(Counting {
        gate: Mutex::default(),
        hello_lookups: AtomicU64::default(),
        inner: MemFs::with_fixture().expect("fixture loads"),
        held: 0.into(),
        open: 0.into(),
        ttl: Ttl(Duration::from_secs(3600)),
        watch: Mutex::new(Watch::Quiet),
    });
    (fs.clone(), Volume::new(fs))
}

#[test]
fn watch_event_drops_a_cached_name_before_expiry() {
    let (fs, volume) = watched();
    let path = wide("\\hello.txt");
    let first = volume.stat(&path).expect("present");
    fs.inner
        .unlink(NodeId::ROOT, name("hello.txt"))
        .expect("external unlink");
    assert_eq!(volume.stat(&path), Ok(first), "unexpired positive lookup");
    *fs.watch.lock().expect("watch clock") = Watch::Changed(Instant::now());
    assert_eq!(volume.stat(&path), Err(ntstatus(Errno::NoEnt)));
    assert_eq!(fs.held.load(Ordering::SeqCst), 0);
}

#[test]
fn watch_event_refreshes_an_open_files_attributes() {
    let (fs, volume) = watched();
    let (handle, first) = volume.open(&wide("\\hello.txt"), 0, 0).expect("open");
    assert_eq!(volume.info(handle), Ok(first));
    let id = fs
        .inner
        .lookup(NodeId::ROOT, name("hello.txt"))
        .expect("lookup")
        .id;
    fs.inner
        .set_len(id, Handle::NONE, 1)
        .expect("external truncate");
    assert_eq!(volume.info(handle), Ok(first), "unexpired attributes");
    *fs.watch.lock().expect("watch clock") = Watch::Changed(Instant::now());
    assert_eq!(volume.info(handle).expect("refresh").file_size, 1);
    fs.inner.forget(id, 1);
    volume.close(handle);
    assert_eq!(fs.held.load(Ordering::SeqCst), 0);
}

#[test]
fn withdrawing_a_lease_cannot_resurrect_an_old_name() {
    let (fs, volume) = watched();
    let path = wide("\\hello.txt");
    volume.stat(&path).expect("populate");
    fs.inner
        .unlink(NodeId::ROOT, name("hello.txt"))
        .expect("external unlink");
    // A paused watch grants no lease. After resync the backend grants the
    // original TTL again, but the invalidated answer must stay gone.
    *fs.watch.lock().expect("watch clock") = Watch::Paused;
    assert_eq!(volume.stat(&path), Err(ntstatus(Errno::NoEnt)));
    *fs.watch.lock().expect("watch clock") = Watch::Quiet;
    assert_eq!(volume.stat(&path), Err(ntstatus(Errno::NoEnt)));
}

#[test]
fn in_flight_lookup_cannot_restore_a_withdrawn_name() {
    let (fs, volume) = watched();
    let path = wide("\\hello.txt");
    std::thread::scope(|scope| {
        let (ready, resume) = fs.block_next_reply();
        let old = scope.spawn(|| volume.stat(&path));
        ready
            .recv_timeout(Duration::from_secs(5))
            .expect("lookup captured");
        fs.inner
            .unlink(NodeId::ROOT, name("hello.txt"))
            .expect("unlink");
        *fs.watch.lock().expect("watch") = Watch::Paused;
        assert_eq!(volume.stat(&path), Err(ntstatus(Errno::NoEnt)));
        resume.send(()).expect("resume");
        old.join().expect("worker").expect("old lookup");
    });
    *fs.watch.lock().expect("watch") = Watch::Quiet;
    assert_eq!(volume.stat(&path), Err(ntstatus(Errno::NoEnt)));
    assert_eq!(fs.held.load(Ordering::SeqCst), 0);
}

#[test]
fn in_flight_getattr_cannot_restore_a_withdrawn_size() {
    let (fs, volume) = watched();
    *fs.watch.lock().expect("watch") = Watch::Paused;
    let (handle, original) = volume
        .open(&wide("\\hello.txt"), 0, 0)
        .expect("open uncached");
    *fs.watch.lock().expect("watch") = Watch::Quiet;
    std::thread::scope(|scope| {
        let (ready, resume) = fs.block_next_reply();
        let old = scope.spawn(|| volume.info(handle));
        ready
            .recv_timeout(Duration::from_secs(5))
            .expect("getattr captured");
        let id = volume.node(handle).expect("open node").found.id;
        fs.inner.set_len(id, Handle::NONE, 1).expect("truncate");
        *fs.watch.lock().expect("watch") = Watch::Paused;
        assert_eq!(volume.info(handle).expect("current size").file_size, 1);
        resume.send(()).expect("resume");
        assert_eq!(old.join().expect("worker"), Ok(original));
    });
    *fs.watch.lock().expect("watch") = Watch::Quiet;
    assert_eq!(volume.info(handle).expect("after resync").file_size, 1);
    volume.close(handle);
}

#[test]
fn zero_ttl_ancestor_prevents_a_cached_descendant() {
    let (fs, volume) = watched();
    let path = wide("\\dir\\a.txt");
    volume.stat(&path).expect("present");
    let dir = fs
        .inner
        .lookup(NodeId::ROOT, name("dir"))
        .expect("directory")
        .id;
    fs.inner
        .unlink(dir, name("a.txt"))
        .expect("external unlink");
    fs.inner.forget(dir, 1);
    assert_eq!(volume.stat(&path), Err(ntstatus(Errno::NoEnt)));
    assert_eq!(fs.held.load(Ordering::SeqCst), 0);
}

#[cfg(all(windows, feature = "winfsp"))]
#[test]
#[ignore = "requires an approved Windows host with WinFsp installed"]
fn watch_event_refreshes_name_through_winfsp() {
    let (fs, _) = watched();
    let point = std::env::temp_dir().join(format!("rusty-fuse-name-{}", std::process::id()));
    let _mount = crate::mount_ro(fs.clone(), point.to_str().expect("mount path")).expect("mount");
    let path = point.join("hello.txt");
    // Open always resolves afresh. Count lookups to distinguish that from a
    // renewed GetSecurityByName lookup; observing the new size alone cannot.
    let query = || {
        let before = fs.hello_lookups.load(Ordering::SeqCst);
        let len = std::fs::File::open(&path)
            .expect("open")
            .metadata()
            .expect("metadata")
            .len();
        (len, fs.hello_lookups.load(Ordering::SeqCst) - before)
    };
    let (original, cold) = query();
    let (unchanged, warm) = query();
    assert_eq!(original, unchanged);
    assert!(
        cold > warm,
        "expected cached name: cold={cold}, warm={warm}"
    );
    fs.inner
        .unlink(NodeId::ROOT, name("hello.txt"))
        .expect("unlink");
    fs.inner
        .add_file(NodeId::ROOT, name("hello.txt"), vec![1])
        .expect("replace");
    *fs.watch.lock().expect("watch") = Watch::Changed(Instant::now());
    let (size, refreshed) = query();
    assert_eq!(size, 1);
    assert!(
        refreshed > warm,
        "expected a new name lookup after replacement"
    );
}

#[cfg(all(windows, feature = "winfsp"))]
#[test]
#[ignore = "requires an approved Windows host with WinFsp installed"]
fn watch_event_refreshes_metadata_through_winfsp() {
    let (fs, _) = watched();
    let point = std::env::temp_dir().join(format!("rusty-fuse-ttl-{}", std::process::id()));
    let _mount = crate::mount_ro(fs.clone(), point.to_str().expect("mount path")).expect("mount");
    let file = std::fs::File::open(point.join("hello.txt")).expect("open");
    let len = || file.metadata().expect("query open handle").len();
    let original = len();
    assert!(original > 1);
    let id = fs
        .inner
        .lookup(NodeId::ROOT, name("hello.txt"))
        .expect("lookup")
        .id;
    fs.inner
        .set_len(id, Handle::NONE, 1)
        .expect("external truncate");
    fs.inner.forget(id, 1);
    assert_eq!(len(), original, "cached before notification");
    *fs.watch.lock().expect("watch clock") = Watch::Changed(Instant::now());
    assert_eq!(len(), 1);
}

enum Watch {
    Quiet,
    Changed(Instant),
    Paused,
}

/// Counts references so leaks and double forgets show.
struct Counting {
    hello_lookups: AtomicU64,
    gate: Mutex<Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>>,
    inner: MemFs,
    ttl: Ttl,
    watch: Mutex<Watch>,
    held: std::sync::atomic::AtomicI64,
    open: std::sync::atomic::AtomicI64,
}

impl Counting {
    fn block_next_reply(&self) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
        let (captured, ready) = std::sync::mpsc::channel();
        let (resume, wait) = std::sync::mpsc::channel();
        *self.gate.lock().expect("gate") = Some((captured, wait));
        (ready, resume)
    }

    fn before_reply(&self) {
        let gate = self.gate.lock().expect("gate").take();
        if let Some((captured, wait)) = gate {
            captured.send(()).expect("signal");
            wait.recv_timeout(Duration::from_secs(5))
                .expect("release reply");
        }
    }
}

impl Filesystem for Counting {
    fn attr_ttl(&self, _: NodeId) -> Ttl {
        match *self.watch.lock().expect("watch clock") {
            Watch::Quiet => self.ttl,
            Watch::Changed(at) => self.ttl.min(Ttl(at.elapsed())),
            Watch::Paused => Ttl::ZERO,
        }
    }

    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<rusty_fuse::Entry, Errno> {
        let entry = self.inner.lookup(parent, name)?;
        if name.as_bytes() == b"hello.txt" {
            self.hello_lookups.fetch_add(1, Ordering::SeqCst);
        }
        self.before_reply();
        self.held.fetch_add(1, Ordering::SeqCst);
        Ok(rusty_fuse::Entry {
            ttl: if name.as_bytes() == b"dir" {
                Ttl::ZERO
            } else {
                self.ttl
            },
            ..entry
        })
    }

    fn getattr(&self, id: NodeId) -> Result<Attr, Errno> {
        let attr = self.inner.getattr(id)?;
        if id != NodeId::ROOT {
            self.before_reply();
        }
        Ok(attr)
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

    fn open(&self, _id: NodeId, _flags: OpenFlags) -> Result<Handle, Errno> {
        self.open.fetch_add(1, Ordering::SeqCst);
        Ok(Handle(9))
    }

    fn read(&self, id: NodeId, fh: Handle, offset: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        self.inner.read(id, fh, offset, buf)
    }

    fn release(&self, _id: NodeId, fh: Handle) {
        assert_eq!(fh, Handle(9));
        self.open.fetch_sub(1, Ordering::SeqCst);
    }

    fn forget(&self, _id: NodeId, nlookup: u64) {
        let n = i64::try_from(nlookup).expect("small count");
        self.held.fetch_sub(n, Ordering::SeqCst);
    }
}

#[test]
fn every_lookup_and_open_is_given_back() {
    let fs = Arc::new(Counting {
        gate: Mutex::default(),
        hello_lookups: AtomicU64::default(),
        inner: MemFs::with_fixture().expect("fixture loads"),
        held: 0.into(),
        open: 0.into(),
        ttl: Ttl::ZERO,
        watch: Mutex::new(Watch::Quiet),
    });
    let volume = Volume::new(fs.clone());
    for path in ["\\", "\\dir\\a.txt", "\\dir\\nope", "\\hello.txt\\x\\y"] {
        let _ = volume.stat(&wide(path));
    }
    let (dir, _) = volume
        .open(&wide("\\dir"), 0, DATA_ACCESS)
        .expect("open dir");
    list(&volume, dir, 1);
    let (file, _) = volume
        .open(&wide("\\dir\\a.txt"), 0, DATA_ACCESS)
        .expect("open file");
    let (_left_open, _) = volume
        .open(&wide("\\hello.txt"), 0, DATA_ACCESS)
        .expect("open other");
    volume.close(dir);
    volume.close(file);
    volume.close_all();
    assert_eq!(fs.held.load(Ordering::SeqCst), 0, "lookup references");
    assert_eq!(fs.open.load(Ordering::SeqCst), 0, "open handles");
}

#[test]
fn filetime_counts_from_1601_and_clamps() {
    use std::time::Duration;
    assert_eq!(filetime(UNIX_EPOCH), EPOCH_TICKS);
    assert_eq!(
        filetime(UNIX_EPOCH + Duration::from_secs(1)),
        EPOCH_TICKS + 10_000_000
    );
    let ancient = UNIX_EPOCH.checked_sub(Duration::from_secs(20_000_000_000));
    if let Some(ancient) = ancient {
        assert_eq!(filetime(ancient), 0);
    }
}

#[test]
fn an_open_that_would_delete_on_close_is_read_only() {
    let (_, volume) = fixture();
    let opened = volume.open(&wide("\\hello.txt"), FILE_DELETE_ON_CLOSE, DATA_ACCESS);
    assert_eq!(opened.map(|_| ()), Err(ntstatus(Errno::ReadOnly)));
    assert!(volume.open(&wide("\\hello.txt"), 0, DATA_ACCESS).is_ok());
}

/// Reclaims a node at its last `forget`, as `rusty_fuse_passthrough` does: its id then
/// answers `Stale`. A `forget` of more than is held panics. `fails` makes `lookup` of
/// one name return an error that `readdir` does not know about.
struct Reclaiming {
    inner: MemFs,
    held: Mutex<HashMap<NodeId, u64>>,
    fails: Mutex<Option<(&'static str, Errno)>>,
}

impl Reclaiming {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: MemFs::with_fixture().expect("fixture loads"),
            held: Mutex::default(),
            fails: Mutex::default(),
        })
    }

    fn fail(&self, name: &'static str, errno: Errno) {
        *self.fails.lock().expect("lock") = Some((name, errno));
    }

    fn held(&self) -> u64 {
        self.held.lock().expect("lock").values().sum()
    }

    fn live(&self, id: NodeId) -> Result<(), Errno> {
        let known = id == NodeId::ROOT || self.held.lock().expect("lock").contains_key(&id);
        known.then_some(()).ok_or(Errno::Stale)
    }
}

impl Filesystem for Reclaiming {
    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<rusty_fuse::Entry, Errno> {
        self.live(parent)?;
        if let Some((failing, errno)) = *self.fails.lock().expect("lock") {
            if name.as_bytes() == failing.as_bytes() {
                return Err(errno);
            }
        }
        let entry = self.inner.lookup(parent, name)?;
        *self.held.lock().expect("lock").entry(entry.id).or_insert(0) += 1;
        Ok(entry)
    }

    fn getattr(&self, id: NodeId) -> Result<Attr, Errno> {
        self.live(id)?;
        self.inner.getattr(id)
    }

    fn readdir(
        &self,
        dir: NodeId,
        cookie: Cookie,
        verifier: Verifier,
        sink: &mut dyn DirSink,
    ) -> Result<Verifier, Errno> {
        self.live(dir)?;
        self.inner.readdir(dir, cookie, verifier, sink)
    }

    fn read(&self, id: NodeId, fh: Handle, offset: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        self.live(id)?;
        self.inner.read(id, fh, offset, buf)
    }

    fn forget(&self, id: NodeId, nlookup: u64) {
        let mut held = self.held.lock().expect("lock");
        let count = held.get_mut(&id).expect("forget of a node not held");
        *count = count.checked_sub(nlookup).expect("forgot more than held");
        if *count == 0 {
            held.remove(&id);
        }
    }
}

#[test]
fn an_open_directory_keeps_its_parent_until_it_is_closed() {
    let fs = Reclaiming::new();
    let volume = Volume::new(fs.clone());
    let (empty, _) = volume
        .open(&wide("\\dir\\empty"), 0, DATA_ACCESS)
        .expect("open");
    assert_eq!(fs.held(), 2, "the directory and its parent");
    assert_eq!(list(&volume, empty, 1), [".", ".."]);
    volume.close(empty);
    volume.close(empty);
    assert_eq!(fs.held(), 0);
}

#[test]
fn every_path_through_a_reclaiming_backend_balances() {
    let fs = Reclaiming::new();
    let volume = Volume::new(fs.clone());
    for path in [
        "\\",
        "\\dir",
        "\\dir\\empty",
        "\\dir\\a.txt",
        "\\dir\\nope",
        "\\dir\\nope\\x",
        "\\dir\\a.txt\\x",
        "\\dir\\.",
    ] {
        let _ = volume.stat(&wide(path));
        assert_eq!(fs.held(), 0, "stat {path}");
    }
    let (file, _) = volume
        .open(&wide("\\dir\\a.txt"), 0, DATA_ACCESS)
        .expect("open file");
    assert_eq!(fs.held(), 1, "a file keeps no parent");
    let (dir, _) = volume
        .open(&wide("\\dir"), 0, DATA_ACCESS)
        .expect("open dir");
    let _left_open = volume
        .open(&wide("\\dir\\empty"), 0, DATA_ACCESS)
        .expect("open empty");
    list(&volume, dir, 1);
    volume.close(file);
    volume.close(dir);
    volume.close_all();
    assert_eq!(fs.held(), 0);
}

#[test]
fn an_entry_that_vanished_is_left_out_of_a_listing() {
    let fs = Reclaiming::new();
    let volume = Volume::new(fs.clone());
    let (dir, _) = volume
        .open(&wide("\\dir"), 0, DATA_ACCESS)
        .expect("open dir");
    fs.fail("a.txt", Errno::NoEnt);
    assert_eq!(list(&volume, dir, 8), [".", "..", "big.bin", "empty"]);
    volume.close(dir);
    assert_eq!(fs.held(), 0);
}

#[test]
fn any_other_lookup_failure_fails_the_listing() {
    for errno in [Errno::Access, Errno::Io, Errno::Stale, Errno::NotDir] {
        let fs = Reclaiming::new();
        let volume = Volume::new(fs.clone());
        let (dir, _) = volume
            .open(&wide("\\dir"), 0, DATA_ACCESS)
            .expect("open dir");
        // `empty` is listed last, so earlier entries were already looked up.
        fs.fail("empty", errno);
        let listed = volume.read_directory(dir, None, &mut |_| true);
        assert_eq!(listed, Err(ntstatus(errno)), "{errno:?}");
        volume.close(dir);
        assert_eq!(fs.held(), 0, "{errno:?}");
    }
}
