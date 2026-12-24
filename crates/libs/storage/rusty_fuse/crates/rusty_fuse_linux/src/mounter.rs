//! How a `/dev/fuse` descriptor gets attached to a directory (D15): the
//! [`Mounter`] seam, with the root `mount(2)` path and the `fusermount3` path behind it.

use std::ffi::CString;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};

use rusty_libc::mount::{mount, umount2, MS_NODEV, MS_NOSUID, MS_RDONLY};
use rusty_libc::{fd, process, socket, Errno};

/// Why a mount or unmount failed.
#[derive(Debug)]
pub enum MountError {
    /// `/dev/fuse` could not be opened.
    Device(std::io::Error),
    /// A system call failed; `what` names it.
    Sys { what: &'static str, errno: Errno },
    /// `fusermount3` could not be run, or refused.
    Helper(String),
    /// The mount point cannot be resolved, or is not a path the kernel can take.
    Path(std::io::Error),
}

impl fmt::Display for MountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Device(e) => write!(f, "cannot open /dev/fuse: {e}"),
            Self::Sys { what, errno } => write!(f, "{what}: {errno:?}"),
            Self::Helper(m) => write!(f, "fusermount3: {m}"),
            Self::Path(e) => write!(f, "mount point: {e}"),
        }
    }
}

impl std::error::Error for MountError {}

/// What a mount is asked to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MountOptions {
    /// The kernel refuses every change (`MS_RDONLY`).
    pub read_only: bool,
}

/// Attaches a FUSE filesystem to a directory, and detaches it.
pub trait Mounter: Send + Sync {
    /// Mounts at `point` and returns the open `/dev/fuse` the kernel will send requests on.
    ///
    /// # Errors
    /// [`MountError`] when the device or the kernel refuses.
    fn mount(&self, point: &Path, options: MountOptions) -> Result<File, MountError>;

    /// Detaches the mount at `point`.
    ///
    /// # Errors
    /// [`MountError`], for example when files are still open on it.
    fn unmount(&self, point: &Path) -> Result<(), MountError>;
}

pub(crate) fn c_path(path: &Path) -> Result<CString, MountError> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|e| MountError::Path(std::io::Error::new(std::io::ErrorKind::InvalidInput, e)))
}

fn open_device() -> Result<File, MountError> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/fuse")
        .map_err(MountError::Device)
}

/// `mount(2)` called directly. Needs `CAP_SYS_ADMIN`, so in practice root; what
/// the cloud container and CI have. Proven by spike B (D20).
#[derive(Clone, Copy, Debug, Default)]
pub struct DirectMount;

impl Mounter for DirectMount {
    fn mount(&self, point: &Path, options: MountOptions) -> Result<File, MountError> {
        let device = open_device()?;
        let (uid, gid) = (process::getuid(), process::getgid());
        let target = c_path(point)?;
        let data = CString::new(format!(
            "fd={},rootmode=40000,user_id={uid},group_id={gid}",
            device.as_raw_fd()
        ))
        .map_err(|e| MountError::Path(std::io::Error::new(std::io::ErrorKind::InvalidInput, e)))?;
        let flags = MS_NOSUID | MS_NODEV | if options.read_only { MS_RDONLY } else { 0 };
        mount(
            Some(c"rusty_fuse"),
            &target,
            Some(c"fuse.rusty_fuse"),
            flags,
            Some(&data),
        )
        .map_err(|errno| MountError::Sys {
            what: "mount(2)",
            errno,
        })?;
        Ok(device)
    }

    fn unmount(&self, point: &Path) -> Result<(), MountError> {
        umount2(&c_path(point)?, 0).map_err(|errno| MountError::Sys {
            what: "umount2",
            errno,
        })
    }
}

/// The setuid `fusermount3` helper: lets an unprivileged user mount. It opens
/// `/dev/fuse` itself and passes the descriptor back over a socket
/// (`_FUSE_COMMFD`). Not exercised by this crate's tests, which run where the
/// helper is absent (OPEN_QUESTIONS Q12).
#[derive(Clone, Copy, Debug, Default)]
pub struct Fusermount3;

impl Fusermount3 {
    fn run(args: &[&std::ffi::OsStr], commfd: Option<i32>) -> Result<(), MountError> {
        let mut cmd = Command::new("fusermount3");
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        if let Some(fd) = commfd {
            cmd.env("_FUSE_COMMFD", fd.to_string());
        }
        let mut child = cmd.spawn().map_err(|e| MountError::Helper(e.to_string()))?;
        let mut said = String::new();
        if let Some(mut err) = child.stderr.take() {
            // The text is only for the error message; a read failure loses nothing else.
            let _ = err.read_to_string(&mut said);
        }
        let status = child
            .wait()
            .map_err(|e| MountError::Helper(e.to_string()))?;
        match status.success() {
            true => Ok(()),
            false => Err(MountError::Helper(format!("{status}: {}", said.trim()))),
        }
    }
}

impl Mounter for Fusermount3 {
    fn mount(&self, point: &Path, options: MountOptions) -> Result<File, MountError> {
        let (ours, theirs) = UnixStream::pair().map_err(|e| MountError::Helper(e.to_string()))?;
        // The helper inherits its end: clear close-on-exec on that one descriptor.
        let theirs_fd = theirs.as_raw_fd();
        fd::fcntl(theirs_fd, fd::F_SETFD, 0).map_err(|errno| MountError::Sys {
            what: "fcntl",
            errno,
        })?;
        let opts = format!(
            "{},nosuid,nodev,fsname=rusty_fuse,subtype=rusty_fuse",
            if options.read_only { "ro" } else { "rw" }
        );
        Self::run(
            &[
                "-o".as_ref(),
                opts.as_ref(),
                "--".as_ref(),
                point.as_os_str(),
            ],
            Some(theirs_fd),
        )?;
        drop(theirs);
        let mut byte = [0u8; 1];
        let got = socket::recv_with_fds(ours.as_raw_fd(), &mut byte, 0).map_err(|errno| {
            MountError::Sys {
                what: "recvmsg",
                errno,
            }
        })?;
        let [raw] = got.fds() else {
            return Err(MountError::Helper("sent no descriptor".to_owned()));
        };
        // SAFETY: `raw` was just received over SCM_RIGHTS, is a descriptor this
        // process owns, and nothing else holds or will close it.
        #[allow(unsafe_code)]
        Ok(unsafe { File::from_raw_fd(*raw) })
    }

    fn unmount(&self, point: &Path) -> Result<(), MountError> {
        Self::run(&["-u".as_ref(), "--".as_ref(), point.as_os_str()], None)
    }
}
