//! The user-namespace mounter (card #1944). Needs `/dev/fuse` and a kernel that
//! allows unprivileged user namespaces; without them each test prints `SKIPPED`
//! and passes. Root works too (the namespace maps root to root).
//!
//! See them run: `cargo test -p rusty_fuse_linux --test userns -- --nocapture`.

#![cfg(target_os = "linux")]

use std::fs;
use std::sync::Arc;

use rusty_fuse_conformance::{MemFs, HELLO};
use rusty_fuse_linux::{mount_ro, Auto, MountError, MountOptions, Mounter, UserNs};

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rusty_fuse_userns-{}-{tag}", std::process::id()));
    fs::create_dir_all(dir.join("mnt")).expect("scratch");
    dir
}

/// Mounts the fixture, or says why it cannot (and the test passes).
fn mounted(mounter: UserNs, dir: &std::path::Path) -> Option<rusty_fuse_linux::Mount> {
    let fs = Arc::new(MemFs::with_fixture().expect("fixture"));
    match mount_ro(fs, &dir.join("mnt"), mounter) {
        Ok(m) => Some(m),
        Err(e @ (MountError::Sys { .. } | MountError::Device(_))) => {
            println!("SKIPPED: user namespaces unavailable here: {e}");
            None
        }
        Err(e) => panic!("mount: {e}"),
    }
}

#[test]
fn serves_inside_the_namespace_and_hides_from_outside() {
    let dir = scratch("serve");
    let userns = UserNs::default();
    let Some(m) = mounted(userns.clone(), &dir) else {
        let _ = fs::remove_dir_all(&dir);
        return;
    };
    let root = userns.root().expect("mounted");
    let inside = root.join(dir.join("mnt").strip_prefix("/").expect("absolute"));
    assert_eq!(fs::read(inside.join("hello.txt")).expect("read"), HELLO);
    assert_eq!(fs::read(inside.join("dir/a.txt")).expect("read"), b"a");
    let write = fs::OpenOptions::new()
        .write(true)
        .open(inside.join("hello.txt"));
    assert_eq!(write.expect_err("read-only").raw_os_error(), Some(30));
    // The documented limit: this namespace sees an empty directory.
    assert_eq!(fs::read_dir(dir.join("mnt")).expect("list").count(), 0);
    m.unmount().expect("unmount");
    assert!(userns.root().is_none());
    fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn a_busy_mount_refuses_to_unmount_and_stays_usable() {
    let dir = scratch("busy");
    let userns = UserNs::default();
    let Some(m) = mounted(userns.clone(), &dir) else {
        let _ = fs::remove_dir_all(&dir);
        return;
    };
    let root = userns.root().expect("mounted");
    let inside = root.join(dir.join("mnt").strip_prefix("/").expect("absolute"));
    let open = fs::File::open(inside.join("hello.txt")).expect("open");
    // `Mount::unmount` consumes the mount, so ask the mounter directly.
    let err = userns.unmount(&dir.join("mnt")).expect_err("busy");
    assert!(matches!(err, MountError::Sys { what: "umount2", errno } if errno.code() == 16));
    assert!(userns.root().is_some());
    drop(open);
    m.unmount().expect("unmount once closed");
    fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn a_failed_mount_leaves_nothing_behind() {
    let dir = scratch("fail");
    let file = dir.join("not-a-dir");
    fs::write(&file, b"x").expect("file");
    let userns = UserNs::default();
    let err = userns
        .mount(&file, MountOptions { read_only: true })
        .expect_err("a file cannot be a mount point");
    println!("failed as expected: {err}");
    assert!(userns.root().is_none());
    fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn auto_falls_back_to_fusermount3_when_the_namespace_path_fails() {
    let dir = scratch("auto");
    let file = dir.join("not-a-dir");
    fs::write(&file, b"x").expect("file");
    let auto = Auto::default();
    // Both paths fail on a file; the error is the fallback's, so it was tried.
    let err = auto
        .mount(&file, MountOptions { read_only: true })
        .expect_err("a file cannot be a mount point");
    assert!(!auto.fell_back(), "nothing is mounted");
    assert!(matches!(err, MountError::Helper(_)), "{err}");
    fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn auto_keeps_the_namespace_path_when_it_works() {
    let dir = scratch("auto-ok");
    let auto = Auto::default();
    let fs_ = Arc::new(MemFs::with_fixture().expect("fixture"));
    let m = match mount_ro(fs_, &dir.join("mnt"), auto.clone()) {
        Ok(m) if !auto.fell_back() => m,
        Ok(m) => {
            println!("SKIPPED: user namespaces unavailable, fell back to fusermount3");
            m.unmount().expect("unmount");
            let _ = fs::remove_dir_all(&dir);
            return;
        }
        Err(e) => {
            println!("SKIPPED: neither path works here: {e}");
            let _ = fs::remove_dir_all(&dir);
            return;
        }
    };
    assert!(auto.userns().root().is_some());
    m.unmount().expect("unmount");
    fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn a_second_mount_through_one_auto_is_refused_and_the_first_still_unmounts() {
    let dir = scratch("auto-twice");
    let auto = Auto::default();
    let fs_ = Arc::new(MemFs::with_fixture().expect("fixture"));
    let Ok(m) = mount_ro(fs_, &dir.join("mnt"), auto.clone()) else {
        println!("SKIPPED: nothing can mount here");
        let _ = fs::remove_dir_all(&dir);
        return;
    };
    let before = auto.fell_back();
    let err = auto
        .clone()
        .mount(&dir.join("mnt"), MountOptions { read_only: true })
        .expect_err("already mounted");
    assert!(
        matches!(err, MountError::Helper(ref m) if m == "already mounted"),
        "{err}"
    );
    assert_eq!(auto.fell_back(), before, "the active backend is kept");
    m.unmount().expect("unmount through the original backend");
    fs::remove_dir_all(&dir).expect("cleanup");
}
