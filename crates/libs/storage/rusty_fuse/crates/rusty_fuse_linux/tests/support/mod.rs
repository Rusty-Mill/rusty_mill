//! Shared by the mount tests: mounting in a scratch directory with root `mount(2)`.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use rusty_fuse::{Filesystem, Writable};
use rusty_fuse_linux::{mount_ro, mount_rw, DirectMount, Mount, MountError};

/// Whether this process can mount; says why not when it cannot.
pub fn skip() -> bool {
    let root = rusty_libc::process::getuid() == 0;
    let device = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/fuse")
        .is_ok();
    if !(root && device) {
        println!("SKIPPED: needs root and a readable /dev/fuse");
    }
    !(root && device)
}

/// A backend mounted in a scratch directory, unmounted and removed on drop.
pub struct Mounted {
    mount: Option<Mount>,
    dir: PathBuf,
}

impl Mounted {
    pub fn new<F: Filesystem + 'static>(tag: &str, fs: Arc<F>) -> Option<Self> {
        Self::with(tag, |point| mount_ro(fs, point, DirectMount))
    }

    /// As [`Mounted::new`], taking changes.
    pub fn writable<W: Writable + 'static>(tag: &str, fs: Arc<W>) -> Option<Self> {
        Self::with(tag, |point| mount_rw(fs, point, DirectMount))
    }

    fn with(tag: &str, mount: impl FnOnce(&Path) -> Result<Mount, MountError>) -> Option<Self> {
        static N: AtomicU32 = AtomicU32::new(0);
        if skip() {
            return None;
        }
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("rusty_fuse_linux-{}-{tag}-{n}", std::process::id()));
        fs::create_dir_all(dir.join("mnt")).expect("scratch");
        let mount = mount(&dir.join("mnt")).unwrap_or_else(|e| panic!("mount: {e}"));
        Some(Self {
            mount: Some(mount),
            dir,
        })
    }

    pub fn path(&self, rest: &str) -> PathBuf {
        self.dir.join("mnt").join(rest)
    }

    pub fn invalidator(&self) -> rusty_fuse_linux::Invalidator {
        self.mount.as_ref().expect("mounted").invalidator()
    }

    pub fn unmount(mut self) {
        self.mount
            .take()
            .expect("mounted")
            .unmount()
            .expect("unmount");
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        drop(self.mount.take());
        let _ = fs::remove_dir(self.dir.join("mnt"));
        let _ = fs::remove_dir(&self.dir);
    }
}

pub fn names(dir: &PathBuf) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .expect("list")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}
