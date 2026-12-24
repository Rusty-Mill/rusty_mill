//! The rusty_fuse Linux adapter: serves a [`rusty_fuse::Filesystem`] to the
//! kernel over raw `/dev/fuse`, with no libfuse and no external crate (D7, D13).
//!
//! [`mount_ro`] mounts a backend read-only and [`mount_rw`] mounts a
//! [`rusty_fuse::Writable`] one; both return a [`Mount`] that detaches when
//! dropped or on [`Mount::unmount`]. The step that attaches the device to a
//! directory is a [`Mounter`]: [`Fusermount3`] for an ordinary user,
//! [`DirectMount`] (root `mount(2)`) where that is not possible, and [`UserNs`]
//! (no helper binary, no root, but a private mount) where the kernel allows
//! user namespaces; [`Auto`] tries it and falls back to [`Fusermount3`].
//!
//! # Behaviour
//! - **Opcodes.** Read: `INIT`, `DESTROY`, `LOOKUP`, `FORGET`, `BATCH_FORGET`,
//!   `GETATTR`, `OPENDIR`, `READDIR`, `RELEASEDIR`, `OPEN`, `READ`, `RELEASE`,
//!   `READLINK`, `STATFS`, `INTERRUPT`. Write: `WRITE`, `SETATTR` (size only),
//!   `FLUSH`, `FSYNC`, `CREATE`, `MKDIR`, `UNLINK`, `RMDIR`, `RENAME`,
//!   `RENAME2` (`RENAME_NOREPLACE` only; `RENAME_EXCHANGE` is `EINVAL`). `SETXATTR`,
//!   `GETXATTR`, `LISTXATTR`, `REMOVEXATTR` only through [`mount_rw_xattrs`]. Every other
//!   opcode, `FALLOCATE` included, answers `ENOSYS`: unsupported by design (divergences LX-1 to LX-3).
//! - **Read-only.** [`mount_ro`] mounts with `MS_RDONLY`, so changes fail with
//!   `EROFS` before they reach the backend.
//! - **Saves.** The backend commits on `FLUSH` (one `close(2)` of a descriptor,
//!   through [`rusty_fuse::Writable::finish`]) and on `FSYNC`, and its
//!   refusal reaches that call: a stale save fails with `EBUSY`. A change a
//!   backend cannot keep, such as a mode or a time, is accepted and not applied.
//! - **Freshness.** Names and attributes are answered with the backend's own
//!   time-to-live (zero unless it overrides [`rusty_fuse::Filesystem::attr_ttl`]
//!   or sets [`rusty_fuse::Entry::ttl`]); a backend that sets one drops stale
//!   entries on a change through [`Mount::invalidator`]. Files open with
//!   direct I/O, so every read reaches the backend and a handle sees the
//!   content it pinned at open even while another handle sees a newer revision.
//! - **Directories.** `.` and `..` are added here; `..` always reports the
//!   root's inode, which the kernel does not use.
//! - **Kernel protocol.** 7.23 and newer kernels, negotiated down to 7.31.
//!   No optional feature is requested.
//! - **Linux only.** The crate is empty on other systems.
//! - **Threads.** [`THREADS`] workers read the same descriptor, so requests
//!   can be served out of order: a `RELEASE` may arrive after the next `OPEN`.

#![cfg(target_os = "linux")]
#![deny(unsafe_code)]

mod mounter;
mod proto;
mod session;
mod userns;

pub use mounter::{DirectMount, Fusermount3, MountError, MountOptions, Mounter};
pub use userns::{Auto, UserNs};

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use rusty_fuse::{Filesystem, Name, NodeId, Writable, Xattrs};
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
    device: Arc<File>,
    mounted: bool,
}

/// Mounts `fs` read-only at `point`, which must be an existing directory; a
/// relative or symlinked path is resolved first.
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
    start(Session::read_only(fs), point, mounter, true)
}

/// Mounts `fs` at `point`, taking changes: create, write, truncate, flush,
/// delete, rename, make and remove directories.
///
/// # Errors
/// [`MountError`] when the mounter fails; nothing is left mounted then.
pub fn mount_rw<W>(
    fs: Arc<W>,
    point: &Path,
    mounter: impl Mounter + 'static,
) -> Result<Mount, MountError>
where
    W: Writable + 'static,
{
    start(Session::writable(fs), point, mounter, false)
}

/// As [`mount_rw`], and serves extended attributes (`setxattr(2)` and friends) from `fs`.
///
/// # Errors
/// [`MountError`] when the mounter fails; nothing is left mounted then.
pub fn mount_rw_xattrs<W>(
    fs: Arc<W>,
    point: &Path,
    mounter: impl Mounter + 'static,
) -> Result<Mount, MountError>
where
    W: Writable + Xattrs + 'static,
{
    start(
        Session::writable(fs.clone()).with_xattrs(fs),
        point,
        mounter,
        false,
    )
}

fn start(
    session: Session,
    point: &Path,
    mounter: impl Mounter + 'static,
    read_only: bool,
) -> Result<Mount, MountError> {
    // Fixed now, so a later `chdir` cannot make the unmount hit another path.
    let point = std::fs::canonicalize(point).map_err(MountError::Path)?;
    let device = Arc::new(mounter.mount(&point, MountOptions { read_only })?);
    let session = Arc::new(session);
    let workers = (0..THREADS)
        .map(|_| {
            let (session, device) = (session.clone(), device.clone());
            std::thread::spawn(move || session.run(&device))
        })
        .collect();
    Ok(Mount {
        point,
        mounter: Box::new(mounter),
        workers,
        device,
        mounted: true,
    })
}

/// Tells the kernel that something changed behind its back, so it drops what it
/// cached for the TTLs a backend gave ([`rusty_fuse::Filesystem::attr_ttl`],
/// [`rusty_fuse::Entry::ttl`]). Cloneable and thread-safe; a backend's change or
/// watch event calls it. After the mount is gone a call fails.
#[derive(Clone)]
pub struct Invalidator(Arc<File>);

impl Invalidator {
    /// Drops the cached attributes and data of `id`.
    ///
    /// # Errors
    /// The I/O error from the device.
    pub fn inode(&self, id: NodeId) -> io::Result<()> {
        self.send(&proto::notify_inval_inode(id.get()))
    }

    /// Drops the cached name `name` in directory `parent`, and what it led to.
    ///
    /// # Errors
    /// The I/O error from the device.
    pub fn entry(&self, parent: NodeId, name: Name<'_>) -> io::Result<()> {
        self.send(&proto::notify_inval_entry(parent.get(), name.as_bytes()))
    }

    fn send(&self, message: &[u8]) -> io::Result<()> {
        match (&*self.0).write(message) {
            Ok(_) => Ok(()),
            // The kernel holds nothing under that id or name: already fresh.
            Err(e) if e.raw_os_error() == Some(2) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

impl Mount {
    /// A handle for telling the kernel to drop what it cached.
    #[must_use]
    pub fn invalidator(&self) -> Invalidator {
        Invalidator(self.device.clone())
    }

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
