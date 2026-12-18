//! The rusty_fuse Linux adapter: serves a [`rusty_fuse::Filesystem`] to the
//! kernel over raw `/dev/fuse`, with no libfuse and no external crate (D7, D13).
//!
//! [`mount_ro`] mounts a backend read-only at a directory and returns a
//! [`Mount`]; dropping it, or [`Mount::unmount`], detaches it. The step that
//! attaches the device to a directory is a [`Mounter`]: [`Fusermount3`] for an
//! ordinary user, [`DirectMount`] (root `mount(2)`) where that is not possible.
//!
//! # Behaviour
//! - **Opcodes.** `INIT`, `DESTROY`, `LOOKUP`, `FORGET`, `BATCH_FORGET`,
//!   `GETATTR`, `OPENDIR`, `READDIR`, `RELEASEDIR`, `OPEN`, `READ`, `RELEASE`,
//!   `READLINK`, `STATFS`, `INTERRUPT`. Every other opcode answers `ENOSYS`.
//! - **Read-only.** The kernel mounts with `MS_RDONLY`, so changes fail with
//!   `EROFS` before they reach the backend; an open for writing that does get
//!   through is passed on, and a read-only backend refuses it.
//! - **Freshness.** Nothing is cached: names and attributes are answered with
//!   the backend's own time-to-live, and the kernel drops its page cache on
//!   every open, so a change in the store shows on the next open.
//! - **Directories.** `.` and `..` are added here; `..` always reports the
//!   root's inode, which the kernel does not use.
//! - **Kernel protocol.** 7.23 to 7.31 and newer kernels, negotiated down to 7.31.
//!   No optional feature is requested.
//! - **Linux only.** The crate is empty on other systems.
//! - **Threads.** [`THREADS`] workers read the same descriptor.

#![cfg(target_os = "linux")]
#![deny(unsafe_code)]

mod mounter;
mod proto;
mod session;

pub use mounter::{DirectMount, Fusermount3, MountError, MountOptions, Mounter};

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use rusty_fuse::Filesystem;
use session::Session;

/// Worker threads serving one mount.
pub const THREADS: usize = 4;

/// A mounted filesystem. Dropping it unmounts it, ignoring a failure (files
/// still open); call [`Mount::unmount`] to see one.
pub struct Mount {
    point: PathBuf,
    mounter: Box<dyn Mounter>,
    workers: Vec<JoinHandle<io::Result<()>>>,
    /// Held so the device stays open until the workers end.
    _device: Arc<File>,
    mounted: bool,
}

/// Mounts `fs` read-only at `point`, which must be an existing directory.
///
/// # Errors
/// [`MountError`] when the mounter fails; nothing is left mounted then.
pub fn mount_ro<F>(
    fs: Arc<F>,
    point: &Path,
    mounter: impl Mounter + 'static,
) -> Result<Mount, MountError>
where
    F: Filesystem + 'static,
{
    let device = Arc::new(mounter.mount(point, MountOptions { read_only: true })?);
    let session = Arc::new(Session::new(fs));
    let workers = (0..THREADS)
        .map(|_| {
            let (session, device) = (session.clone(), device.clone());
            std::thread::spawn(move || session.run(&device))
        })
        .collect();
    Ok(Mount {
        point: point.to_owned(),
        mounter: Box::new(mounter),
        workers,
        _device: device,
        mounted: true,
    })
}

impl Mount {
    /// Detaches the mount and waits for the workers.
    ///
    /// # Errors
    /// The unmount failure (`EBUSY` while files are open on it, in which case
    /// the mount stays), or the I/O error that stopped a worker.
    pub fn unmount(mut self) -> Result<(), MountError> {
        self.mounter.unmount(&self.point)?;
        self.mounted = false;
        self.join()
    }

    /// Waits until the mount is detached from outside (`umount`), then returns.
    ///
    /// # Errors
    /// The I/O error that stopped a worker.
    pub fn wait(mut self) -> Result<(), MountError> {
        let done = self.join();
        self.mounted = false;
        done
    }

    fn join(&mut self) -> Result<(), MountError> {
        let mut failure = None;
        for worker in self.workers.drain(..) {
            match worker.join() {
                Ok(Ok(())) => {}
                Ok(Err(e)) => failure = Some(MountError::Device(e)),
                Err(_) => failure = Some(MountError::Helper("a worker panicked".to_owned())),
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

impl Drop for Mount {
    fn drop(&mut self) {
        if !self.mounted {
            return;
        }
        // A destructor cannot report: use `unmount` to see why one fails.
        if self.mounter.unmount(&self.point).is_ok() {
            let _ = self.join();
        }
    }
}
