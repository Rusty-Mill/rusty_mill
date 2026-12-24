//! Two writable passthroughs over temp folders, one standing in for the real
//! folder and one for the virtual tree (`MemFs` takes no creates or
//! removals): conformance on each, then the union's own rules (D1182).

use std::fs;
use std::path::Path;

use rusty_fuse::{Errno, Filesystem, Handle, Name, NodeId, NodeKind, OpenFlags, Writable};
use rusty_fuse_conformance::{assert_fixture, assert_writable, collect_dir, fixture, FixtureItem};
use rusty_fuse_passthrough::PassthroughFs;
use rusty_fuse_union::{Placement, UnionFs};
use tempfile::TempDir;

type Union = UnionFs<PassthroughFs, PassthroughFs>;

/// The two folders; `path` is the real one.
struct Dirs {
    real: TempDir,
    virt: TempDir,
}

impl Dirs {
    fn new() -> Self {
        Self {
            real: TempDir::new().expect("temp dir"),
            virt: TempDir::new().expect("temp dir"),
        }
    }

    fn path(&self) -> &Path {
        self.real.path()
    }
}

fn name(s: &str) -> Name<'_> {
    Name::try_from(s).expect("valid test name")
}

fn real_fs(dir: &Path) -> PassthroughFs {
    PassthroughFs::new(dir).expect("mirror").writable()
}

/// Real: `a.md`, `r.txt`, `d/x`, `only_real/`. Virtual: `a.md`, `v.md`, `d/y`.
fn sample() -> (Dirs, Union) {
    let dirs = Dirs::new();
    let (r, v) = (dirs.real.path(), dirs.virt.path());
    fs::write(r.join("a.md"), "real a").expect("write");
    fs::write(r.join("r.txt"), "real r").expect("write");
    fs::create_dir(r.join("d")).expect("mkdir");
    fs::write(r.join("d/x"), "real x").expect("write");
    fs::create_dir(r.join("only_real")).expect("mkdir");
    fs::write(v.join("a.md"), "virt a").expect("write");
    fs::write(v.join("v.md"), "virt v").expect("write");
    fs::create_dir(v.join("d")).expect("mkdir");
    fs::write(v.join("d/y"), "virt y").expect("write");
    let fs = UnionFs::new(real_fs(r), real_fs(v));
    (dirs, fs)
}

fn names(fs: &Union, dir: NodeId) -> Vec<String> {
    let (names, _) = collect_dir(fs, dir);
    names
        .into_iter()
        .map(|n| String::from_utf8(n).expect("utf8"))
        .collect()
}

fn lookup(fs: &Union, dir: NodeId, n: &str) -> NodeId {
    fs.lookup(dir, name(n)).expect("lookup").id
}

fn read(fs: &Union, id: NodeId) -> Vec<u8> {
    let mut buf = vec![0u8; 256];
    let n = fs.read(id, Handle::NONE, 0, &mut buf).expect("read");
    buf.truncate(n);
    buf
}

fn load_fixture(dir: &Path) {
    for item in fixture() {
        match item {
            FixtureItem::Dir(rel) => fs::create_dir(dir.join(rel)).expect("mkdir"),
            FixtureItem::File(rel, data) => fs::write(dir.join(rel), data).expect("write"),
        }
    }
}

#[test]
fn conforms_with_the_tree_on_the_real_side() {
    let tmp = Dirs::new();
    load_fixture(tmp.path());
    let fs = UnionFs::new(real_fs(tmp.path()), real_fs(tmp.virt.path()));
    assert_fixture(&fs);
    assert_writable(&fs);
    assert_eq!(
        fs::read(tmp.path().join("hello.txt")).expect("host"),
        b"saved\n"
    );
}

#[test]
fn conforms_with_the_tree_on_the_virtual_side() {
    let tmp = Dirs::new();
    load_fixture(tmp.virt.path());
    let fs = UnionFs::new(real_fs(tmp.path()), real_fs(tmp.virt.path()));
    assert_fixture(&fs);
    assert_writable(&fs);
    assert_eq!(
        fs::read(tmp.virt.path().join("hello.txt")).expect("virtual"),
        b"saved\n"
    );
}

#[test]
fn listing_merges_and_real_wins_a_clash() {
    let (_tmp, fs) = sample();
    assert_eq!(
        names(&fs, NodeId::ROOT),
        ["a-virtual.md", "a.md", "d", "only_real", "r.txt", "v.md"]
    );
    assert_eq!(read(&fs, lookup(&fs, NodeId::ROOT, "a.md")), b"real a");
    assert_eq!(
        read(&fs, lookup(&fs, NodeId::ROOT, "a-virtual.md")),
        b"virt a"
    );
    assert_eq!(read(&fs, lookup(&fs, NodeId::ROOT, "v.md")), b"virt v");
    let d = lookup(&fs, NodeId::ROOT, "d");
    assert_eq!(names(&fs, d), ["x", "y"]);
    assert_eq!(read(&fs, lookup(&fs, d, "y")), b"virt y");
    assert_eq!(read(&fs, lookup(&fs, d, "x")), b"real x");
    assert_eq!(fs.getattr(d).expect("getattr").kind, NodeKind::Dir);
}

#[test]
fn ids_are_stable_between_readdir_and_lookup() {
    let (_tmp, fs) = sample();
    let (_, _) = collect_dir(&fs, NodeId::ROOT);
    let again = lookup(&fs, NodeId::ROOT, "a-virtual.md");
    assert_eq!(again, lookup(&fs, NodeId::ROOT, "a-virtual.md"));
    let listed = {
        let mut sink = rusty_fuse_conformance::CappedSink::new(100);
        fs.readdir(
            NodeId::ROOT,
            rusty_fuse::Cookie::START,
            rusty_fuse::Verifier::NONE,
            &mut sink,
        )
        .expect("readdir");
        sink.entries
    };
    let (_, id, _, _) = listed
        .iter()
        .find(|(n, ..)| n == b"a-virtual.md")
        .expect("listed")
        .clone();
    assert_eq!(id, again);
}

#[test]
fn missing_and_unrenamed_names_are_not_found() {
    let (_tmp, fs) = sample();
    for n in ["nope", "zzz-virtual.md", "v-virtual.md", "r-virtual.txt"] {
        assert_eq!(
            fs.lookup(NodeId::ROOT, name(n)).map(|_| ()),
            Err(Errno::NoEnt),
            "{n}"
        );
    }
    let file = lookup(&fs, NodeId::ROOT, "a.md");
    assert_eq!(fs.lookup(file, name("x")).map(|_| ()), Err(Errno::NotDir));
}

#[test]
fn writes_to_existing_files_go_to_their_own_side() {
    let (tmp, fs) = sample();
    let virt_a = lookup(&fs, NodeId::ROOT, "a-virtual.md");
    let fh = fs.open(virt_a, OpenFlags::WRITE).expect("open");
    assert_eq!(fs.write(virt_a, fh, 0, b"VIRT"), Ok(4));
    assert_eq!(fs.flush(virt_a, fh), Ok(()));
    fs.release(virt_a, fh);
    assert_eq!(
        fs::read(tmp.virt.path().join("a.md")).expect("virtual"),
        b"VIRT a"
    );
    let real_a = lookup(&fs, NodeId::ROOT, "a.md");
    let fh = fs.open(real_a, OpenFlags::WRITE).expect("open");
    assert_eq!(fs.write(real_a, fh, 0, b"REAL"), Ok(4));
    fs.release(real_a, fh);
    assert_eq!(fs::read(tmp.path().join("a.md")).expect("host"), b"REAL a");
    assert_eq!(
        read(&fs, virt_a),
        b"VIRT a",
        "the two a.md files are separate"
    );
}

#[test]
fn a_new_file_in_a_shared_folder_is_staged_then_placed_off_the_save_path() {
    let (tmp, fs) = sample();
    let (entry, fh) = fs.create(NodeId::ROOT, name("new.md")).expect("create");
    assert_eq!(fs.write(entry.id, fh, 0, b"draft"), Ok(5));
    assert_eq!(fs.flush(entry.id, fh), Ok(()), "a save never blocks");
    assert_eq!(fs.finish(entry.id, fh), Ok(()));
    assert!(!tmp.path().join("new.md").exists(), "not stored yet");
    assert_eq!(
        fs.decide(entry.id, Placement::Real),
        Err(Errno::Conflict),
        "still open"
    );
    fs.release(entry.id, fh);

    assert!(names(&fs, NodeId::ROOT).contains(&"new.md".to_owned()));
    assert_eq!(read(&fs, lookup(&fs, NodeId::ROOT, "new.md")), b"draft");
    assert_eq!(fs.getattr(entry.id).expect("getattr").size, 5);
    let pending = fs.pending().expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!((pending[0].id, pending[0].len), (entry.id, 5));
    assert_eq!(
        fs.create(NodeId::ROOT, name("new.md")).map(|_| ()),
        Err(Errno::Exists)
    );

    assert_eq!(fs.decide(entry.id, Placement::Real), Ok(()));
    assert_eq!(fs::read(tmp.path().join("new.md")).expect("host"), b"draft");
    assert!(fs.pending().expect("pending").is_empty());
    assert_eq!(
        lookup(&fs, NodeId::ROOT, "new.md"),
        entry.id,
        "the node keeps its id"
    );
    assert_eq!(read(&fs, entry.id), b"draft");
    assert_eq!(
        fs.decide(entry.id, Placement::Real),
        Err(Errno::NoEnt),
        "already placed"
    );
}

#[test]
fn a_staged_file_can_go_to_the_virtual_side_and_can_be_removed() {
    let (tmp, fs) = sample();
    let (entry, fh) = fs.create(NodeId::ROOT, name("p.md")).expect("create");
    assert_eq!(fs.write(entry.id, fh, 0, b"to vmd"), Ok(6));
    fs.release(entry.id, fh);
    assert_eq!(fs.decide(entry.id, Placement::Virtual), Ok(()));
    assert!(!tmp.path().join("p.md").exists());
    assert_eq!(
        fs::read(tmp.virt.path().join("p.md")).expect("virtual"),
        b"to vmd"
    );
    assert_eq!(read(&fs, lookup(&fs, NodeId::ROOT, "p.md")), b"to vmd");

    let (gone, fh) = fs.create(NodeId::ROOT, name("tmp.md")).expect("create");
    fs.release(gone.id, fh);
    assert_eq!(fs.unlink(NodeId::ROOT, name("tmp.md")), Ok(()));
    assert!(fs.pending().expect("pending").is_empty());
    assert_eq!(
        fs.lookup(NodeId::ROOT, name("tmp.md")).map(|_| ()),
        Err(Errno::NoEnt)
    );
    assert_eq!(fs.getattr(gone.id), Err(Errno::Stale));
}

#[test]
fn a_staged_file_refuses_what_it_cannot_do() {
    let (_tmp, fs) = sample();
    let (entry, fh) = fs.create(NodeId::ROOT, name("s.md")).expect("create");
    let moved = fs.rename(
        NodeId::ROOT,
        name("s.md"),
        NodeId::ROOT,
        name("t.md"),
        false,
    );
    assert_eq!(moved, Err(Errno::NotSupported));
    assert_eq!(fs.rmdir(NodeId::ROOT, name("s.md")), Err(Errno::NotDir));
    assert_eq!(
        fs.write(entry.id, fh, u64::MAX, b"x"),
        Err(Errno::FileTooLarge)
    );
    assert_eq!(fs.set_len(entry.id, fh, 4), Ok(()));
    assert_eq!(fs.len(entry.id, fh), Ok(4));
}

#[test]
fn defaults_route_new_files_without_staging() {
    let (tmp, fs) = sample();
    let fs = fs.with_default(Placement::Virtual);
    let (v, _) = fs.create(NodeId::ROOT, name("dv.md")).expect("create");
    assert!(!tmp.path().join("dv.md").exists());
    assert!(tmp.virt.path().join("dv.md").exists());
    assert_eq!(fs.getattr(v.id).expect("getattr").size, 0);

    let d = lookup(&fs, NodeId::ROOT, "d");
    fs.set_folder_default(d, Placement::Real).expect("remember");
    let (r, fh) = fs.create(d, name("dr.md")).expect("create");
    assert_eq!(fs.write(r.id, fh, 0, b"x"), Ok(1));
    assert_eq!(fs.flush(r.id, fh), Ok(()));
    assert_eq!(fs::read(tmp.path().join("d/dr.md")).expect("host"), b"x");
    assert!(fs.pending().expect("pending").is_empty());

    let file = lookup(&fs, NodeId::ROOT, "r.txt");
    assert_eq!(
        fs.set_folder_default(file, Placement::Real),
        Err(Errno::NotDir)
    );
}

#[test]
fn a_folder_on_one_side_takes_new_files_there_whatever_the_default() {
    let (tmp, fs) = sample();
    let fs = fs.with_default(Placement::Virtual);
    let only = lookup(&fs, NodeId::ROOT, "only_real");
    let (e, _) = fs.create(only, name("n.txt")).expect("create");
    assert!(tmp.path().join("only_real/n.txt").exists());
    assert_eq!(fs.getattr(e.id).expect("getattr").kind, NodeKind::File);
}

#[test]
fn mkdir_goes_real_and_names_in_use_are_refused() {
    let (tmp, fs) = sample();
    let made = fs.mkdir(NodeId::ROOT, name("fresh")).expect("mkdir");
    assert_eq!(made.attr.kind, NodeKind::Dir);
    assert!(tmp.path().join("fresh").is_dir());
    for taken in ["a.md", "v.md", "d", "a-virtual.md"] {
        assert_eq!(
            fs.mkdir(NodeId::ROOT, name(taken)).map(|_| ()),
            Err(Errno::Exists),
            "{taken}"
        );
        assert_eq!(
            fs.create(NodeId::ROOT, name(taken)).map(|_| ()),
            Err(Errno::Exists),
            "{taken}"
        );
    }
}

#[test]
fn unlink_removes_from_the_side_the_name_came_from() {
    let (tmp, fs) = sample();
    assert_eq!(fs.unlink(NodeId::ROOT, name("a-virtual.md")), Ok(()));
    assert!(tmp.path().join("a.md").exists(), "the real a.md stays");
    assert_eq!(
        names(&fs, NodeId::ROOT)
            .iter()
            .filter(|n| n.starts_with("a"))
            .count(),
        1
    );
    assert!(!tmp.virt.path().join("a.md").exists());
    assert_eq!(fs.unlink(NodeId::ROOT, name("v.md")), Ok(()));
    assert!(!tmp.virt.path().join("v.md").exists());
    assert_eq!(fs.unlink(NodeId::ROOT, name("r.txt")), Ok(()));
    assert!(!tmp.path().join("r.txt").exists());
    assert_eq!(fs.unlink(NodeId::ROOT, name("r.txt")), Err(Errno::NoEnt));
    assert_eq!(
        fs.unlink(NodeId::ROOT, name("d")),
        Err(Errno::IsDir),
        "a merged directory"
    );
    assert_eq!(
        fs.unlink(NodeId::ROOT, name("only_real")),
        Err(Errno::IsDir)
    );
}

#[test]
fn rmdir_removes_one_sided_directories_and_refuses_shared_ones() {
    let (tmp, fs) = sample();
    assert_eq!(fs.rmdir(NodeId::ROOT, name("d")), Err(Errno::NotEmpty));
    assert_eq!(fs.rmdir(NodeId::ROOT, name("only_real")), Ok(()));
    assert!(!tmp.path().join("only_real").exists());
    assert_eq!(fs.rmdir(NodeId::ROOT, name("a.md")), Err(Errno::NotDir));
    let d = lookup(&fs, NodeId::ROOT, "d");
    assert_eq!(fs.unlink(d, name("x")), Ok(()));
    assert_eq!(fs.unlink(d, name("y")), Ok(()));
    assert_eq!(
        fs.rmdir(NodeId::ROOT, name("d")),
        Err(Errno::NotSupported),
        "two halves are never removed together"
    );
    assert!(tmp.path().join("d").is_dir() && tmp.virt.path().join("d").is_dir());
}

#[test]
fn rename_stays_on_one_side() {
    let (tmp, fs) = sample();
    let r = lookup(&fs, NodeId::ROOT, "r.txt");
    let moved = fs.rename(
        NodeId::ROOT,
        name("r.txt"),
        NodeId::ROOT,
        name("r2.txt"),
        false,
    );
    assert_eq!(moved, Ok(()));
    assert!(tmp.path().join("r2.txt").exists());
    assert_eq!(
        lookup(&fs, NodeId::ROOT, "r2.txt"),
        r,
        "the node keeps its id"
    );

    let v = lookup(&fs, NodeId::ROOT, "v.md");
    let moved = fs.rename(
        NodeId::ROOT,
        name("v.md"),
        NodeId::ROOT,
        name("w.md"),
        false,
    );
    assert_eq!(moved, Ok(()));
    assert!(tmp.virt.path().join("w.md").exists());
    assert_eq!(lookup(&fs, NodeId::ROOT, "w.md"), v);
    let clashed = fs.rename(
        NodeId::ROOT,
        name("a-virtual.md"),
        NodeId::ROOT,
        name("b.md"),
        false,
    );
    assert_eq!(clashed, Ok(()), "a renamed clash is the virtual file");
    assert_eq!(read(&fs, lookup(&fs, NodeId::ROOT, "b.md")), b"virt a");
    assert_eq!(read(&fs, lookup(&fs, NodeId::ROOT, "a.md")), b"real a");
}

#[test]
fn rename_refuses_to_cross_sides_or_move_a_shared_directory() {
    let (_tmp, fs) = sample();
    for replace in [false, true] {
        let over = fs.rename(
            NodeId::ROOT,
            name("r.txt"),
            NodeId::ROOT,
            name("v.md"),
            replace,
        );
        assert_eq!(
            over,
            Err(Errno::Exists),
            "real over virtual-only, replace={replace}"
        );
    }
    let moved = fs.rename(NodeId::ROOT, name("d"), NodeId::ROOT, name("e"), false);
    assert_eq!(moved, Err(Errno::NotSupported));
    let missing = fs.rename(NodeId::ROOT, name("nope"), NodeId::ROOT, name("e"), false);
    assert_eq!(missing, Err(Errno::NoEnt));
    let only = lookup(&fs, NodeId::ROOT, "only_real");
    let into_real_only = fs.rename(NodeId::ROOT, name("v.md"), only, name("v.md"), false);
    assert_eq!(
        into_real_only,
        Err(Errno::NotSupported),
        "virtual file into a real-only folder"
    );
}

#[test]
fn readdir_resumes_and_notices_a_changed_folder() {
    let (_tmp, fs) = sample();
    let mut first = rusty_fuse_conformance::CappedSink::new(2);
    let verifier = fs
        .readdir(
            NodeId::ROOT,
            rusty_fuse::Cookie::START,
            rusty_fuse::Verifier::NONE,
            &mut first,
        )
        .expect("first page");
    assert_eq!(first.entries.len(), 2);
    let resume = first.entries[1].3;
    let mut rest = rusty_fuse_conformance::CappedSink::new(100);
    fs.readdir(NodeId::ROOT, resume, verifier, &mut rest)
        .expect("resume");
    assert_eq!(rest.entries.len(), 4);
    fs.unlink(NodeId::ROOT, name("v.md")).expect("unlink");
    let stale = fs.readdir(NodeId::ROOT, resume, verifier, &mut rest);
    assert_eq!(stale, Err(Errno::Stale));
}

#[test]
fn staging_fires_an_event_and_the_prompt_lists_and_places() {
    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    let (tmp, fs) = sample();
    let fs = fs.with_staged_events(tx);
    assert_eq!(fs.prompt("list"), "none");
    let (entry, fh) = fs.create(NodeId::ROOT, name("new.md")).expect("create");
    let event = rx.try_recv().expect("an event on staging");
    assert_eq!(
        (event.id, event.name.as_slice()),
        (entry.id, &b"new.md"[..])
    );
    assert_eq!(fs.write(entry.id, fh, 0, b"draft"), Ok(5));
    fs.release(entry.id, fh);
    assert_eq!(fs.prompt("list"), format!("{}\t5\tnew.md", entry.id.get()));

    assert!(fs.prompt("place 0 real").starts_with("error: bad id"));
    assert!(
        fs.prompt("place 9999 real").starts_with("error:"),
        "not staged"
    );
    assert!(fs
        .prompt(&format!("place {} left", entry.id.get()))
        .starts_with("error: bad side"));
    assert!(fs.prompt("nope").starts_with("error: expected"));
    assert_eq!(
        fs.prompt(&format!("place {} real", entry.id.get())),
        format!("placed {} real", entry.id.get())
    );
    assert_eq!(fs::read(tmp.path().join("new.md")).expect("host"), b"draft");
    assert_eq!(fs.prompt("list"), "none");
}

#[test]
fn a_dropped_event_receiver_never_fails_a_save() {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    drop(rx);
    let (_tmp, fs) = sample();
    let fs = fs.with_staged_events(tx);
    assert!(fs.create(NodeId::ROOT, name("x.md")).is_ok());
}

// Unix only: a Windows host cannot hold the non-UTF-8 names this creates.
#[cfg(unix)]
#[test]
fn a_full_event_channel_drops_events_and_list_escapes_odd_names() {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let (_tmp, fs) = sample();
    let fs = fs.with_staged_events(tx);
    for n in [&b"a\nb\t.md"[..], b"\xff.md", b"\xfe.md"] {
        let n = Name::new(n).expect("name");
        assert!(
            fs.create(NodeId::ROOT, n).is_ok(),
            "a full channel never fails a save"
        );
    }
    assert_eq!(rx.try_iter().count(), 1, "bounded: the rest were dropped");
    let list = fs.prompt("list");
    assert_eq!(list.lines().count(), 3, "one row per file: {list}");
    assert!(list.contains("a\\nb\\t.md") && list.contains("\\xff.md") && list.contains("\\xfe.md"));
}

#[test]
fn drain_places_staged_files_at_unmount() {
    let (tmp, fs) = sample();
    let (entry, fh) = fs.create(NodeId::ROOT, name("late.md")).expect("create");
    assert_eq!(fs.write(entry.id, fh, 0, b"kept"), Ok(4));
    fs.release(entry.id, fh);
    assert_eq!(fs.drain(Placement::Real), Ok(()));
    assert_eq!(fs::read(tmp.path().join("late.md")).expect("host"), b"kept");
    assert!(fs.pending().expect("pending").is_empty());
}

#[test]
fn drain_names_what_it_cannot_place_instead_of_losing_it_silently() {
    let (tmp, fs) = sample();
    let (entry, fh) = fs.create(NodeId::ROOT, name("open.md")).expect("create");
    assert_eq!(fs.write(entry.id, fh, 0, b"held"), Ok(4));
    // Still open: it cannot be placed, and drain must say so.
    let err = fs
        .drain(Placement::Real)
        .expect_err("an open file is not placed");
    assert_eq!(err.cause, Errno::Conflict);
    assert_eq!(err.files.len(), 1);
    assert_eq!(
        (err.files[0].name.as_slice(), err.files[0].len),
        (&b"open.md"[..], 4)
    );
    assert!(err.to_string().contains("open.md (4 bytes)"));
    assert!(!tmp.path().join("open.md").exists());
    fs.release(entry.id, fh);
    assert_eq!(fs.drain(Placement::Real), Ok(()), "a retry places it");
}

#[test]
fn a_saturated_event_channel_never_hides_a_staged_file_from_pending_or_drain() {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let (tmp, fs) = sample();
    let fs = fs.with_staged_events(tx);
    // Saturate, then drop the receiver: every later event is lost.
    let (a, fa) = fs.create(NodeId::ROOT, name("a1.md")).expect("create");
    assert_eq!(fs.write(a.id, fa, 0, b"one"), Ok(3));
    fs.release(a.id, fa);
    drop(rx);
    let (b, fb) = fs.create(NodeId::ROOT, name("b1.md")).expect("create");
    assert_eq!(fs.write(b.id, fb, 0, b"two"), Ok(3));
    // `b1.md` stays open, so it cannot be placed.
    let mut listed: Vec<_> = fs
        .pending()
        .expect("pending")
        .into_iter()
        .map(|p| p.id)
        .collect();
    listed.sort();
    assert_eq!(
        listed,
        [a.id, b.id],
        "pending is authoritative, events or not"
    );

    let left = fs
        .drain(Placement::Real)
        .expect_err("an open file is reported");
    assert_eq!(left.files.len(), 1);
    assert_eq!(left.files[0].id, b.id);
    assert_eq!(fs::read(tmp.path().join("a1.md")).expect("host"), b"one");
    assert!(
        !tmp.path().join("b1.md").exists(),
        "never claimed as placed"
    );

    fs.release(b.id, fb);
    assert_eq!(fs.drain(Placement::Real), Ok(()));
    assert_eq!(fs::read(tmp.path().join("b1.md")).expect("host"), b"two");
    assert_eq!(fs.prompt("list"), "none");
}
