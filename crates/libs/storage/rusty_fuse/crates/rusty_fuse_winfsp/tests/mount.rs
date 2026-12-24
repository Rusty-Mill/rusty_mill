//! Real read-only mounts of `memfs`. Needs the WinFsp driver: without it every test
//! prints `SKIPPED` and passes, so CI without WinFsp stays green.
//!
//! See them run: `cargo test -p rusty_fuse_winfsp --features winfsp --test mount -- --nocapture`.
//!
//! Status codes are read from real Win32 calls, as an application sees them:
//! `GetLastError`, and `RtlGetLastNtStatus` for the NTSTATUS behind it.
#![cfg(all(windows, feature = "winfsp"))]

mod support;

use std::sync::Arc;

use rusty_fuse::{Errno, NodeId};
use rusty_fuse_conformance::{big_contents, MemFs, HELLO};
use rusty_fuse_winfsp::{mount_ro, ntstatus, MountError};
use support::*;

#[test]
fn lists_and_reads_the_fixture() {
    let Some(mounted) = Mounted::fixture("read") else {
        return;
    };
    let root = mounted.path("");
    assert_eq!(names(&root), ["dir", "hello.txt"]);
    assert_eq!(names(&mounted.path("dir")), ["a.txt", "big.bin", "empty"]);
    assert!(names(&mounted.path("dir\\empty")).is_empty());

    assert_eq!(
        std::fs::read(mounted.path("hello.txt")).expect("read"),
        HELLO
    );
    assert_eq!(
        std::fs::read(mounted.path("dir\\big.bin")).expect("read"),
        big_contents()
    );
    let meta = std::fs::metadata(mounted.path("dir\\big.bin")).expect("metadata");
    assert!(meta.is_file() && meta.len() == big_contents().len() as u64);
    assert!(std::fs::metadata(mounted.path("dir"))
        .expect("metadata")
        .is_dir());
    assert_eq!(
        read_at(&mounted.path("hello.txt"), 7, 5),
        Ok(HELLO[7..12].to_vec())
    );
    assert_eq!(read_at(&mounted.path("hello.txt"), 1000, 5), Ok(Vec::new()));
    assert_eq!(
        read_at(&mounted.path("dir\\big.bin"), 65_000, 10_000),
        Ok(big_contents()[65_000..].to_vec())
    );
}

#[test]
fn two_handles_on_one_file_are_independent() {
    let Some(mounted) = Mounted::fixture("handles") else {
        return;
    };
    let path = mounted.path("hello.txt");
    let mut first = std::fs::File::open(&path).expect("open");
    let second = std::fs::File::open(&path).expect("open again");
    drop(second);
    let mut text = Vec::new();
    std::io::Read::read_to_end(&mut first, &mut text).expect("read after the other closed");
    assert_eq!(text, HELLO);
}

#[test]
fn a_listing_longer_than_one_buffer_is_complete() {
    let fs = Arc::new(MemFs::new());
    let expected: Vec<String> = (0..3000)
        .map(|i| format!("file-{i:05}-{}", "x".repeat(60)))
        .collect();
    for name in &expected {
        add_file(&fs, NodeId::ROOT, name, b"");
    }
    let Some(mounted) = Mounted::new("long", fs) else {
        return;
    };
    assert_eq!(names(&mounted.path("")), expected);
}

#[test]
fn volume_is_reported_read_only_and_case_sensitive() {
    let Some(mounted) = Mounted::fixture("volume") else {
        return;
    };
    let info = volume_information(&mounted.path(""));
    println!("volume: {info:?}");
    assert_eq!(info.file_system, "rusty_fuse");
    assert_eq!(info.label, "rusty_fuse");
    assert_eq!(info.max_component, 255);
    assert!(info.flags & FILE_READ_ONLY_VOLUME != 0, "read-only");
    assert!(
        info.flags & FILE_CASE_SENSITIVE_SEARCH != 0,
        "case-sensitive"
    );
}

#[test]
fn every_change_is_refused_and_the_backend_is_untouched() {
    let fs = Arc::new(MemFs::with_fixture().expect("fixture loads"));
    let Some(mounted) = Mounted::new("write", fs.clone()) else {
        return;
    };
    // The read-only ACL answers first: every change is "access denied".
    let denied = Outcome {
        status: ntstatus(Errno::Access),
        win32: 5,
    };
    let mut wrong = Vec::new();
    for (label, outcome) in changes(&mounted.path("")) {
        println!("| {label} | {outcome} |");
        if outcome != denied {
            wrong.push(format!("{label}: {outcome}"));
        }
    }
    assert!(wrong.is_empty(), "not refused as expected: {wrong:#?}");
    rusty_fuse_conformance::assert_fixture(&*fs);
    assert_eq!(names(&mounted.path("")), ["dir", "hello.txt"]);
    assert_eq!(
        std::fs::read(mounted.path("hello.txt")).expect("read"),
        HELLO
    );
}

#[test]
fn path_errors_match_ntfs() {
    let Some(mounted) = Mounted::fixture("paths") else {
        return;
    };
    let ntfs = NtfsFixture::new("paths");
    let on_mount = path_errors(&mounted.path(""));
    let on_ntfs = path_errors(&ntfs.root());
    let mut differ = Vec::new();
    for ((label, mount), (_, disk)) in on_mount.iter().zip(&on_ntfs) {
        println!("| {label} | {mount} | {disk} |");
        if mount != disk {
            differ.push(*label);
        }
    }
    // Known differences. WinFsp's driver answers the first two itself (the backend is
    // never asked); the third is the port's case-sensitive names.
    assert_eq!(
        differ,
        [
            "read a directory handle",
            "open a file with a trailing backslash",
            "open in another case",
        ]
    );
}

#[test]
fn each_port_error_arrives_as_its_table_status() {
    let Some(mounted) = Mounted::new("errno", Arc::new(Faulty::new())) else {
        return;
    };
    let mut wrong = Vec::new();
    for errno in ALL_ERRNOS {
        for site in ["lookup", "open", "read"] {
            let outcome = fault(&mounted.path(""), site, errno);
            let expected = ntstatus(errno);
            println!("| {errno:?} | {site} | {expected:#010x} | {outcome} |");
            if outcome.status != expected {
                wrong.push(format!("{errno:?} at {site}: {outcome}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_backend_panic_is_an_io_error_and_the_mount_survives() {
    let Some(mounted) = Mounted::new("panic", Arc::new(Faulty::new())) else {
        return;
    };
    let outcome = read_at(&mounted.path("panic"), 0, 4).expect_err("the backend panics");
    assert_eq!(outcome.status, ntstatus(Errno::Io));
    assert!(open_read(&mounted.path("panic")).is_success());
}

#[test]
fn a_symlink_is_not_shown() {
    let fs = Arc::new(MemFs::with_fixture().expect("fixture loads"));
    fs.add_symlink(
        NodeId::ROOT,
        "link".try_into().expect("name"),
        b"hello.txt".to_vec(),
    )
    .expect("add link");
    let Some(mounted) = Mounted::new("symlink", fs) else {
        return;
    };
    assert_eq!(names(&mounted.path("")), ["dir", "hello.txt"]);
    assert_eq!(
        open_read(&mounted.path("link")).status,
        ntstatus(Errno::NoEnt)
    );
    let skipped: Vec<_> = mounted.skipped().into_iter().map(|s| s.name).collect();
    assert_eq!(skipped, [b"link".to_vec()]);
}

#[test]
fn drop_unmounts_even_with_a_handle_open() {
    let fs = Arc::new(MemFs::with_fixture().expect("fixture loads"));
    let Some(mounted) = Mounted::new("drop", fs.clone()) else {
        return;
    };
    let path = mounted.path("hello.txt");
    let held = std::fs::File::open(&path).expect("open");
    let at = mounted.path("");
    drop(mounted);
    assert!(std::fs::metadata(&at).is_err(), "mount point is gone");
    assert!(std::fs::read(&path).is_err());
    drop(held);
    assert_eq!(Arc::strong_count(&fs), 1, "the backend was released");
}

#[test]
fn mounts_on_a_free_drive_letter() {
    if skip() {
        return;
    }
    let letter = free_drive_letter();
    let root = std::path::PathBuf::from(format!("{letter}\\"));
    let mount = mount_ro(
        Arc::new(MemFs::with_fixture().expect("fixture loads")),
        &letter,
    )
    .expect("mount on a drive letter");
    println!("mounted on {letter}");
    assert_eq!(names(&root), ["dir", "hello.txt"]);
    assert_eq!(std::fs::read(root.join("hello.txt")).expect("read"), HELLO);
    drop(mount);
    assert!(std::fs::metadata(&root).is_err(), "{letter} is gone");
}

#[test]
fn a_bad_mount_point_is_an_error() {
    if skip() {
        return;
    }
    let fs = Arc::new(MemFs::new());
    assert_eq!(
        mount_ro(fs.clone(), "").map(drop),
        Err(MountError::InvalidMountPoint)
    );
    // An existing directory cannot become a mount point.
    let existing = std::env::temp_dir();
    let result = mount_ro(fs.clone(), existing.to_str().expect("utf-8 temp dir")).map(drop);
    println!("existing directory: {result:?}");
    assert!(matches!(
        result,
        Err(MountError::Winfsp {
            call: "FspFileSystemSetMountPoint",
            ..
        })
    ));
    assert_eq!(
        Arc::strong_count(&fs),
        1,
        "a failed mount releases the backend"
    );
}
