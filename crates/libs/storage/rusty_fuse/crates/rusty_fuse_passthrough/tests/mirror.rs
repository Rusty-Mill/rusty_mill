//! Mirrors a real temporary directory (plain NTFS on Windows) and runs the
//! shared conformance assertions plus passthrough-specific checks.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use rusty_fuse::{Cookie, Errno, Filesystem, Handle, Name, NodeId, NodeKind, OpenFlags, Writable};
use rusty_fuse_conformance::{
    assert_fixture, assert_writable, collect_dir, fixture, CappedSink, FixtureItem,
};
use rusty_fuse_passthrough::PassthroughFs;

/// A uniquely named directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let unique = format!(
            "rusty_fuse_passthrough-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(unique);
        fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            eprintln!("could not remove {}: {e}", self.0.display());
        }
    }
}

/// A temp dir holding the conformance fixture under `tree/`, so tests can
/// also place things outside the mirrored root.
fn fixture_dir() -> (TempDir, PathBuf) {
    let tmp = TempDir::new();
    let root = tmp.path().join("tree");
    fs::create_dir(&root).expect("create tree");
    for item in fixture() {
        match item {
            FixtureItem::Dir(rel) => fs::create_dir(root.join(rel)).expect("create fixture dir"),
            FixtureItem::File(rel, data) => fs::write(root.join(rel), data).expect("write file"),
        }
    }
    (tmp, root)
}

fn name(s: &str) -> Name<'_> {
    Name::try_from(s).expect("valid test name")
}

#[test]
fn passthrough_passes_the_shared_assertions() {
    let (_tmp, root) = fixture_dir();
    let fs = PassthroughFs::new(&root).expect("mirror the fixture");
    assert_fixture(&fs);
}

#[test]
fn root_must_be_an_existing_directory() {
    let (tmp, root) = fixture_dir();
    assert_eq!(
        PassthroughFs::new(tmp.path().join("absent")).err(),
        Some(Errno::NoEnt)
    );
    assert_eq!(
        PassthroughFs::new(root.join("hello.txt")).err(),
        Some(Errno::NotDir)
    );
}

#[test]
fn a_default_mirror_refuses_every_change() {
    let (_tmp, root) = fixture_dir();
    let fs = PassthroughFs::new(&root).expect("mirror");
    let hello = fs.lookup(NodeId::ROOT, name("hello.txt")).expect("lookup");
    assert_eq!(fs.open(hello.id, OpenFlags::WRITE), Err(Errno::ReadOnly));
    assert_eq!(
        fs.create(NodeId::ROOT, name("n")).map(|_| ()),
        Err(Errno::ReadOnly)
    );
    assert_eq!(
        fs.mkdir(NodeId::ROOT, name("n")).map(|_| ()),
        Err(Errno::ReadOnly)
    );
    assert_eq!(
        fs.unlink(NodeId::ROOT, name("hello.txt")),
        Err(Errno::ReadOnly)
    );
    assert_eq!(fs.rmdir(NodeId::ROOT, name("dir")), Err(Errno::ReadOnly));
    let renamed = fs.rename(
        NodeId::ROOT,
        name("hello.txt"),
        NodeId::ROOT,
        name("n"),
        false,
    );
    assert_eq!(renamed, Err(Errno::ReadOnly));
}

#[test]
fn handles_belong_to_their_node_and_die_on_release() {
    let (_tmp, root) = fixture_dir();
    let fs = PassthroughFs::new(&root).expect("mirror");
    let hello = fs
        .lookup(NodeId::ROOT, name("hello.txt"))
        .expect("lookup hello");
    let dir = fs.lookup(NodeId::ROOT, name("dir")).expect("lookup dir");
    let a = fs.lookup(dir.id, name("a.txt")).expect("lookup a");
    let fh = fs.open(hello.id, OpenFlags::READ).expect("open");
    let mut buf = [0u8; 4];
    assert_eq!(
        fs.read(a.id, fh, 0, &mut buf),
        Err(Errno::BadHandle),
        "handle of another node"
    );
    fs.release(hello.id, fh);
    assert_eq!(
        fs.read(hello.id, fh, 0, &mut buf),
        Err(Errno::BadHandle),
        "released handle"
    );
    assert_eq!(
        fs.read(hello.id, Handle(9_999), 0, &mut buf),
        Err(Errno::BadHandle)
    );
}

#[test]
fn host_changes_show_through_and_invalidate_cookies() {
    let (_tmp, root) = fixture_dir();
    let fs = PassthroughFs::new(&root).expect("mirror");
    let (before, verifier) = collect_dir(&fs, NodeId::ROOT);
    fs::write(root.join("new.txt"), b"fresh").expect("add a file on the host");
    let mut sink = CappedSink::new(8);
    let resumed = fs.readdir(NodeId::ROOT, Cookie(1), verifier, &mut sink);
    assert_eq!(
        resumed,
        Err(Errno::Stale),
        "old cookie after the directory changed"
    );
    let (after, fresh) = collect_dir(&fs, NodeId::ROOT);
    assert_ne!(fresh, verifier);
    assert_eq!(after.len(), before.len() + 1);
    let new = fs
        .lookup(NodeId::ROOT, name("new.txt"))
        .expect("new file is visible");
    assert_eq!(new.attr.size, 5);
}

#[test]
fn deleted_nodes_report_noent() {
    let (_tmp, root) = fixture_dir();
    let fs = PassthroughFs::new(&root).expect("mirror");
    let hello = fs.lookup(NodeId::ROOT, name("hello.txt")).expect("lookup");
    fs::remove_file(root.join("hello.txt")).expect("delete on the host");
    assert_eq!(fs.getattr(hello.id), Err(Errno::NoEnt));
    assert_eq!(
        fs.lookup(NodeId::ROOT, name("hello.txt")),
        Err(Errno::NoEnt)
    );
}

#[test]
fn forget_drops_the_node_and_ids_are_not_reused() {
    let (_tmp, root) = fixture_dir();
    let fs = PassthroughFs::new(&root).expect("mirror");
    let first = fs.lookup(NodeId::ROOT, name("hello.txt")).expect("lookup");
    fs.forget(first.id, 1);
    assert_eq!(
        fs.getattr(first.id),
        Err(Errno::Stale),
        "forgotten id is unknown"
    );
    let again = fs
        .lookup(NodeId::ROOT, name("hello.txt"))
        .expect("lookup again");
    assert_ne!(again.id, first.id);
    fs.forget(NodeId::ROOT, u64::MAX);
    assert!(fs.getattr(NodeId::ROOT).is_ok(), "root is never forgotten");
}

#[test]
fn names_that_could_leave_the_root_are_refused() {
    let (_tmp, root) = fixture_dir();
    let fs = PassthroughFs::new(&root).expect("mirror");
    assert_eq!(
        Name::new(b".."),
        Err(Errno::Inval),
        "the port refuses .. itself"
    );
    assert_eq!(Name::new(b"../x"), Err(Errno::Inval), "and / separators");
    if cfg!(windows) {
        for bad in ["..\\..\\x", "dir\\a.txt", "C:", "hello.txt:stream"] {
            assert_eq!(
                fs.lookup(NodeId::ROOT, name(bad)),
                Err(Errno::Inval),
                "{bad}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn symlinks_are_served_and_never_followed() {
    use rusty_fuse::Verifier;
    use std::os::unix::fs::symlink;
    let (tmp, root) = fixture_dir();
    let outside = tmp.path().join("outside");
    fs::create_dir(&outside).expect("create outside dir");
    fs::write(outside.join("secret.txt"), b"secret").expect("write secret");
    symlink(&outside, root.join("escape")).expect("dir symlink");
    symlink("dir/a.txt", root.join("link")).expect("file symlink");

    let fs = PassthroughFs::new(&root).expect("mirror");
    rusty_fuse_conformance::assert_symlink(&fs, "link", b"dir/a.txt");
    let escape = fs
        .lookup(NodeId::ROOT, name("escape"))
        .expect("lookup escape");
    assert_eq!(escape.attr.kind, NodeKind::Symlink);
    assert_eq!(fs.lookup(escape.id, name("secret.txt")), Err(Errno::NotDir));
    let mut sink = CappedSink::new(8);
    let listed = fs.readdir(escape.id, Cookie::START, Verifier::NONE, &mut sink);
    assert_eq!(
        listed,
        Err(Errno::NotDir),
        "readdir does not follow a directory symlink"
    );
    let link = fs.lookup(NodeId::ROOT, name("link")).expect("lookup link");
    assert_eq!(
        fs.read(link.id, Handle::NONE, 0, &mut [0u8; 8]),
        Err(Errno::Inval)
    );
}

#[cfg(unix)]
#[test]
fn an_ancestor_swapped_for_a_symlink_is_refused() {
    use std::os::unix::fs::symlink;
    let (tmp, root) = fixture_dir();
    let fs = PassthroughFs::new(&root).expect("mirror");
    let dir = fs.lookup(NodeId::ROOT, name("dir")).expect("lookup dir");
    let a = fs.lookup(dir.id, name("a.txt")).expect("lookup a.txt");

    let outside = tmp.path().join("outside");
    fs::create_dir(&outside).expect("create outside dir");
    fs::write(outside.join("a.txt"), b"secret").expect("write decoy");
    fs::rename(root.join("dir"), tmp.path().join("moved")).expect("move dir away");
    symlink(&outside, root.join("dir")).expect("swap in a symlink");

    assert_eq!(
        fs.read(a.id, Handle::NONE, 0, &mut [0u8; 8]),
        Err(Errno::NotDir)
    );
    assert_eq!(fs.lookup(dir.id, name("a.txt")), Err(Errno::NotDir));
}

#[cfg(windows)]
#[test]
fn windows_lookups_follow_ntfs_case_rules() {
    let (_tmp, root) = fixture_dir();
    let fs = PassthroughFs::new(&root).expect("mirror");
    let upper = fs
        .lookup(NodeId::ROOT, name("HELLO.TXT"))
        .expect("NTFS is case-insensitive");
    assert_eq!(upper.attr.kind, NodeKind::File);
}

#[test]
fn a_read_reaching_the_signed_offset_limit_is_end_of_file() {
    let (_tmp, root) = fixture_dir();
    let fs = PassthroughFs::new(&root).expect("mirror the fixture");
    let hello = fs.lookup(NodeId::ROOT, name("hello.txt")).expect("lookup");
    let mut buf = [0u8; 5];
    for at in [i64::MAX as u64 - 2, i64::MAX as u64, i64::MAX as u64 + 1] {
        assert_eq!(fs.read(hello.id, Handle::NONE, at, &mut buf), Ok(0), "{at}");
    }
}

fn writable(root: &Path) -> PassthroughFs {
    PassthroughFs::new(root).expect("mirror").writable()
}

#[test]
fn writable_passes_the_shared_write_assertions_and_hits_the_host() {
    let (_tmp, root) = fixture_dir();
    let fs = writable(&root);
    assert_fixture(&fs);
    assert_writable(&fs);
    assert_eq!(
        fs::read(root.join("hello.txt")).expect("host read"),
        b"saved\n"
    );
}

#[test]
fn create_makes_an_empty_file_and_refuses_a_taken_name() {
    let (_tmp, root) = fixture_dir();
    let fs = writable(&root);
    let (entry, fh) = fs.create(NodeId::ROOT, name("new.txt")).expect("create");
    assert_eq!(entry.attr.kind, NodeKind::File);
    assert_eq!(entry.attr.size, 0);
    assert_eq!(fs.write(entry.id, fh, 0, b"hi"), Ok(2));
    assert_eq!(fs.flush(entry.id, fh), Ok(()));
    fs.release(entry.id, fh);
    assert_eq!(fs::read(root.join("new.txt")).expect("host read"), b"hi");
    let again = fs.create(NodeId::ROOT, name("new.txt")).map(|_| ());
    assert_eq!(again, Err(Errno::Exists));
    let dir = fs.lookup(NodeId::ROOT, name("dir")).expect("dir");
    let (inner, _) = fs.create(dir.id, name("b.txt")).expect("create in dir");
    assert!(root.join("dir/b.txt").is_file());
    let file_parent = fs.create(inner.id, name("x")).map(|_| ());
    assert_eq!(file_parent, Err(Errno::NotDir));
}

#[test]
fn mkdir_and_rmdir_cover_taken_missing_and_non_empty() {
    let (_tmp, root) = fixture_dir();
    let fs = writable(&root);
    let made = fs.mkdir(NodeId::ROOT, name("fresh")).expect("mkdir");
    assert_eq!(made.attr.kind, NodeKind::Dir);
    assert!(root.join("fresh").is_dir());
    assert_eq!(
        fs.mkdir(NodeId::ROOT, name("fresh")).map(|_| ()),
        Err(Errno::Exists)
    );
    assert_eq!(fs.rmdir(NodeId::ROOT, name("fresh")), Ok(()));
    assert!(!root.join("fresh").exists());
    assert_eq!(fs.rmdir(NodeId::ROOT, name("fresh")), Err(Errno::NoEnt));
    assert_eq!(fs.rmdir(NodeId::ROOT, name("dir")), Err(Errno::NotEmpty));
    assert_eq!(
        fs.rmdir(NodeId::ROOT, name("hello.txt")),
        Err(Errno::NotDir)
    );
}

#[test]
fn unlink_removes_files_and_refuses_directories_and_missing_names() {
    let (_tmp, root) = fixture_dir();
    let fs = writable(&root);
    let hello = fs.lookup(NodeId::ROOT, name("hello.txt")).expect("hello");
    assert_eq!(fs.unlink(NodeId::ROOT, name("hello.txt")), Ok(()));
    assert!(!root.join("hello.txt").exists());
    assert_eq!(
        fs.getattr(hello.id),
        Err(Errno::NoEnt),
        "the old id reports gone"
    );
    assert_eq!(
        fs.unlink(NodeId::ROOT, name("hello.txt")),
        Err(Errno::NoEnt)
    );
    assert_eq!(fs.unlink(NodeId::ROOT, name("dir")), Err(Errno::IsDir));
}

#[test]
fn rename_keeps_ids_and_handles_and_honours_replace() {
    let (_tmp, root) = fixture_dir();
    let fs = writable(&root);
    let hello = fs.lookup(NodeId::ROOT, name("hello.txt")).expect("hello");
    let fh = fs.open(hello.id, OpenFlags::WRITE).expect("open");
    assert_eq!(
        fs.rename(
            NodeId::ROOT,
            name("hello.txt"),
            NodeId::ROOT,
            name("moved.txt"),
            false
        ),
        Ok(())
    );
    assert!(root.join("moved.txt").is_file() && !root.join("hello.txt").exists());
    let moved = fs.lookup(NodeId::ROOT, name("moved.txt")).expect("moved");
    assert_eq!(moved.id, hello.id, "the node keeps its id");
    assert_eq!(
        fs.write(hello.id, fh, 0, b"J"),
        Ok(1),
        "the handle still works"
    );
    fs.release(hello.id, fh);
    assert_eq!(
        fs::read(root.join("moved.txt")).expect("host read")[0],
        b'J'
    );

    let dir = fs.lookup(NodeId::ROOT, name("dir")).expect("dir");
    let a = fs.lookup(dir.id, name("a.txt")).expect("a");
    let clash = fs.rename(
        NodeId::ROOT,
        name("moved.txt"),
        dir.id,
        name("a.txt"),
        false,
    );
    assert_eq!(clash, Err(Errno::Exists));
    let over = fs.rename(NodeId::ROOT, name("moved.txt"), dir.id, name("a.txt"), true);
    assert_eq!(over, Ok(()));
    assert_eq!(
        fs.getattr(a.id),
        Err(Errno::Stale),
        "the replaced node is gone"
    );
    assert_eq!(
        fs::read(root.join("dir/a.txt")).expect("host read")[0],
        b'J'
    );
}

#[test]
fn rename_directories_move_their_subtree_and_refuse_bad_targets() {
    let (_tmp, root) = fixture_dir();
    let fs = writable(&root);
    let dir = fs.lookup(NodeId::ROOT, name("dir")).expect("dir");
    let big = fs.lookup(dir.id, name("big.bin")).expect("big");
    let empty = fs.lookup(dir.id, name("empty")).expect("empty");
    let into_self = fs.rename(NodeId::ROOT, name("dir"), empty.id, name("x"), false);
    assert_eq!(into_self, Err(Errno::Inval));
    let dir_over_file = fs.rename(
        NodeId::ROOT,
        name("dir"),
        NodeId::ROOT,
        name("hello.txt"),
        true,
    );
    assert_eq!(dir_over_file, Err(Errno::NotDir));
    let file_over_dir = fs.rename(
        NodeId::ROOT,
        name("hello.txt"),
        NodeId::ROOT,
        name("dir"),
        true,
    );
    assert_eq!(file_over_dir, Err(Errno::IsDir));
    let missing = fs.rename(NodeId::ROOT, name("nope"), NodeId::ROOT, name("x"), false);
    assert_eq!(missing, Err(Errno::NoEnt));
    assert_eq!(
        fs.rename(
            NodeId::ROOT,
            name("dir"),
            NodeId::ROOT,
            name("renamed"),
            false
        ),
        Ok(())
    );
    let attr = fs.getattr(big.id).expect("child id follows its parent");
    assert_eq!(attr.size, rusty_fuse_conformance::BIG_LEN as u64);
    let found = fs.lookup(NodeId::ROOT, name("renamed")).expect("renamed");
    assert_eq!(found.id, dir.id);
}

#[test]
fn write_handles_are_checked() {
    let (_tmp, root) = fixture_dir();
    let fs = writable(&root);
    let hello = fs.lookup(NodeId::ROOT, name("hello.txt")).expect("hello");
    let a = fs.lookup(NodeId::ROOT, name("dir")).expect("dir");
    let read_fh = fs.open(hello.id, OpenFlags::READ).expect("open to read");
    assert_eq!(fs.write(hello.id, read_fh, 0, b"x"), Err(Errno::Access));
    assert_eq!(fs.flush(hello.id, read_fh), Ok(()), "nothing to flush");
    let write_fh = fs.open(hello.id, OpenFlags::WRITE).expect("open to write");
    assert_eq!(
        fs.write(a.id, write_fh, 0, b"x"),
        Err(Errno::BadHandle),
        "wrong node"
    );
    assert_eq!(
        fs.write(hello.id, Handle(9999), 0, b"x"),
        Err(Errno::BadHandle)
    );
    assert_eq!(fs.open(a.id, OpenFlags::WRITE), Err(Errno::IsDir));
}

#[cfg(windows)]
#[test]
fn windows_case_only_rename_needs_no_replace() {
    let (_tmp, root) = fixture_dir();
    let fs = writable(&root);
    let hello = fs
        .lookup(NodeId::ROOT, name("hello.txt"))
        .expect("lookup hello");
    fs.rename(
        NodeId::ROOT,
        name("hello.txt"),
        NodeId::ROOT,
        name("Hello.txt"),
        false,
    )
    .expect("a case-only rename replaces nothing");
    let on_disk: Vec<_> = fs::read_dir(&root)
        .expect("list root")
        .map(|e| e.expect("entry").file_name())
        .collect();
    assert!(on_disk.iter().any(|n| n == "Hello.txt"), "{on_disk:?}");
    let renamed = fs
        .lookup(NodeId::ROOT, name("Hello.txt"))
        .expect("lookup new case");
    assert_eq!(renamed.id, hello.id);
}

/// Junctions need no privilege, unlike Windows symlinks.
#[cfg(windows)]
#[test]
fn windows_unlink_removes_a_junction_and_leaves_its_target() {
    let (tmp, root) = fixture_dir();
    let outside = tmp.path().join("outside");
    fs::create_dir(&outside).expect("create outside dir");
    fs::write(outside.join("keep.txt"), b"keep").expect("write target file");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(root.join("junction"))
        .arg(&outside)
        .output()
        .expect("run mklink");
    assert!(made.status.success(), "{made:?}");

    let fs = writable(&root);
    let junction = fs
        .lookup(NodeId::ROOT, name("junction"))
        .expect("lookup junction");
    assert_eq!(junction.attr.kind, NodeKind::Symlink);
    assert_eq!(fs.rmdir(NodeId::ROOT, name("junction")), Err(Errno::NotDir));
    fs.unlink(NodeId::ROOT, name("junction"))
        .expect("unlink junction");
    assert!(!root.join("junction").exists());
    assert!(outside.join("keep.txt").exists(), "the target is untouched");
}

#[cfg(target_os = "linux")]
#[test]
fn a_replaced_root_fails_opens_closed_instead_of_mixing_trees() {
    let (tmp, root) = fixture_dir();
    let fs = writable(&root);
    let a = fs.lookup(NodeId::ROOT, name("hello.txt")).expect("lookup");
    fs::rename(&root, tmp.path().join("old-tree")).expect("move root away");
    fs::create_dir(&root).expect("replacement root");
    fs::write(root.join("hello.txt"), b"other tree").expect("decoy");

    assert_eq!(
        fs.read(a.id, Handle::NONE, 0, &mut [0u8; 8]),
        Err(Errno::Stale)
    );
    assert_eq!(
        fs.create(NodeId::ROOT, name("new.txt")).err(),
        Some(Errno::Stale)
    );
    assert!(!tmp.path().join("old-tree/new.txt").exists());
}
