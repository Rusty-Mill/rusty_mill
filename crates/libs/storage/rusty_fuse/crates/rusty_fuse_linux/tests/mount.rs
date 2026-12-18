//! Real read-only mounts through the kernel, over `memfs` and a SQLite store.
//! They mount with `mount(2)` ([`DirectMount`]), so they need root and
//! `/dev/fuse`: without either each test prints `SKIPPED` and passes.
//!
//! See them run: `sudo cargo test -p rusty_fuse_linux --test mount -- --nocapture`.

#![cfg(target_os = "linux")]

use std::fs;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;

use rusty_fuse::{Name, NodeId};
use rusty_fuse_conformance::{big_contents, text_big_contents, MemFs, HELLO};
use rusty_fuse_vmd::VmdFs;
use rusty_vmd::{DocPath, DocStore, MemStore, Vmd};
use rusty_vmd_sqlite::SqliteStore;

mod support;

use support::*;

fn fixture() -> Option<Mounted> {
    Mounted::new("fixture", Arc::new(MemFs::with_fixture().expect("fixture")))
}

#[test]
fn lists_and_reads_the_fixture() {
    let Some(m) = fixture() else { return };
    assert_eq!(names(&m.path("")), ["dir", "hello.txt"]);
    assert_eq!(names(&m.path("dir")), ["a.txt", "big.bin", "empty"]);
    assert!(names(&m.path("dir/empty")).is_empty());
    assert_eq!(fs::read(m.path("hello.txt")).expect("read"), HELLO);
    assert_eq!(
        fs::read(m.path("dir/big.bin")).expect("read"),
        big_contents()
    );
    let meta = fs::metadata(m.path("dir/big.bin")).expect("stat");
    assert!(meta.is_file() && meta.len() == big_contents().len() as u64);
    assert!(fs::metadata(m.path("dir")).expect("stat").is_dir());
}

#[test]
fn ranged_reads_stop_at_the_end() {
    let Some(m) = fixture() else { return };
    let mut f = fs::File::open(m.path("hello.txt")).expect("open");
    f.seek(SeekFrom::Start(7)).expect("seek");
    let mut five = [0u8; 5];
    f.read_exact(&mut five).expect("read");
    assert_eq!(&five, &HELLO[7..12]);
    f.seek(SeekFrom::Start(1000)).expect("seek");
    assert_eq!(f.read(&mut five).expect("read"), 0);
    let mut big = fs::File::open(m.path("dir/big.bin")).expect("open");
    big.seek(SeekFrom::Start(65_000)).expect("seek");
    let mut tail = Vec::new();
    big.read_to_end(&mut tail).expect("read");
    assert_eq!(tail, big_contents()[65_000..]);
}

#[test]
fn a_missing_name_is_not_found_and_a_file_is_not_a_directory() {
    let Some(m) = fixture() else { return };
    let err = fs::metadata(m.path("nope")).expect_err("absent");
    assert_eq!(err.kind(), ErrorKind::NotFound);
    let err = fs::read_dir(m.path("hello.txt")).expect_err("a file");
    assert_eq!(err.raw_os_error(), Some(20));
}

#[test]
fn every_change_is_refused_as_read_only() {
    let Some(m) = fixture() else { return };
    let erofs = Some(30);
    let write = fs::OpenOptions::new().write(true).open(m.path("hello.txt"));
    assert_eq!(write.expect_err("write").raw_os_error(), erofs);
    assert_eq!(
        fs::File::create(m.path("new"))
            .expect_err("create")
            .raw_os_error(),
        erofs
    );
    assert_eq!(
        fs::remove_file(m.path("hello.txt"))
            .expect_err("unlink")
            .raw_os_error(),
        erofs
    );
    assert_eq!(
        fs::create_dir(m.path("d"))
            .expect_err("mkdir")
            .raw_os_error(),
        erofs
    );
    let moved = fs::rename(m.path("hello.txt"), m.path("b"));
    assert_eq!(moved.expect_err("rename").raw_os_error(), erofs);
}

#[test]
fn a_listing_longer_than_one_buffer_is_complete() {
    let fs_ = Arc::new(MemFs::new());
    let expected: Vec<String> = (0..3000)
        .map(|i| format!("file-{i:05}-{}", "x".repeat(60)))
        .collect();
    for name in &expected {
        let name = Name::try_from(name.as_str()).expect("name");
        fs_.add_file(NodeId::ROOT, name, Vec::new()).expect("add");
    }
    let Some(m) = Mounted::new("long", fs_) else {
        return;
    };
    assert_eq!(names(&m.path("")), expected);
}

#[test]
fn symlinks_report_their_target() {
    let fs_ = Arc::new(MemFs::with_fixture().expect("fixture"));
    let name = Name::try_from("link").expect("name");
    fs_.add_symlink(NodeId::ROOT, name, b"hello.txt".to_vec())
        .expect("add");
    let Some(m) = Mounted::new("link", fs_) else {
        return;
    };
    assert_eq!(
        fs::read_link(m.path("link")).expect("readlink"),
        PathBuf::from("hello.txt")
    );
    assert_eq!(fs::read(m.path("link")).expect("through the link"), HELLO);
}

#[test]
fn the_mount_is_a_fuse_filesystem_and_ends_when_unmounted() {
    let Some(m) = fixture() else { return };
    let stat = rusty_libc::fs::statfs(
        &std::ffi::CString::new(m.path("").to_str().expect("utf-8")).expect("path"),
    );
    assert_eq!(
        stat.expect("statfs").f_type,
        0x6573_5546,
        "FUSE_SUPER_MAGIC"
    );
    m.unmount();
}

#[test]
fn a_store_change_shows_on_the_next_open() {
    let dir = std::env::temp_dir().join(format!("rusty_fuse_linux-vmd-{}", std::process::id()));
    fs::create_dir_all(&dir).expect("scratch");
    let db = dir.join("docs.db");
    let mut writer = SqliteStore::open(&db).expect("create");
    let put = |store: &mut SqliteStore, path: &str, body: &str| {
        let path = DocPath::parse(path).expect("path");
        let head = store.read(&path, None).ok().map(|d| d.rev.id);
        store.write(&path, body, head, 1_000).expect("write");
    };
    put(&mut writer, "hello.txt", "hello\n");
    put(
        &mut writer,
        "dir/big.md",
        &String::from_utf8(text_big_contents()).expect("text"),
    );
    let docs = SqliteStore::open_read_only(&db).expect("open");
    let fs_ = Arc::new(VmdFs::new(Vmd::new(docs, MemStore::new())));
    if let Some(m) = Mounted::new("vmd", fs_) {
        assert_eq!(names(&m.path("")), ["dir", "hello.txt"]);
        assert_eq!(fs::read(m.path("hello.txt")).expect("read"), b"hello\n");
        assert_eq!(
            fs::read(m.path("dir/big.md")).expect("read"),
            text_big_contents()
        );
        put(
            &mut writer,
            "hello.txt",
            "changed, and longer than before\n",
        );
        assert_eq!(
            fs::read(m.path("hello.txt")).expect("read"),
            b"changed, and longer than before\n"
        );
        // Two handles over one update: each keeps the revision it opened, and neither
        // fills the page cache the other reads from.
        let mut old = fs::File::open(m.path("hello.txt")).expect("open");
        let mut first = [0u8; 4];
        old.read_exact(&mut first).expect("read");
        put(&mut writer, "hello.txt", "newer content\n");
        let mut new = fs::File::open(m.path("hello.txt")).expect("open");
        let (mut from_old, mut from_new) = (String::new(), String::new());
        old.read_to_string(&mut from_old).expect("read old");
        new.read_to_string(&mut from_new).expect("read new");
        assert_eq!(from_new, "newer content\n");
        assert!(!from_old.contains("newer"), "{from_old:?}");
        put(&mut writer, "new/added.md", "added");
        assert_eq!(fs::read(m.path("new/added.md")).expect("read"), b"added");
        let write = fs::OpenOptions::new().write(true).open(m.path("hello.txt"));
        assert!(write.is_err(), "a read-only mount takes no writes");
    }
    fs::remove_dir_all(&dir).expect("clean up");
}
