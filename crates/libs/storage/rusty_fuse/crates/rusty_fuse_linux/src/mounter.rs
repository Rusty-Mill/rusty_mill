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
    fn run(
        program: &std::ffi::OsStr,
        args: &[&std::ffi::OsStr],
        commfd: Option<i32>,
    ) -> Result<(), MountError> {
        let mut cmd = Command::new(program);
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

/// The helper's name, looked up on `PATH`.
const HELPER: &str = "fusermount3";

impl Mounter for Fusermount3 {
    fn mount(&self, point: &Path, options: MountOptions) -> Result<File, MountError> {
        mount_via(HELPER.as_ref(), point, options)
    }

    fn unmount(&self, point: &Path) -> Result<(), MountError> {
        Self::run(
            HELPER.as_ref(),
            &["-u".as_ref(), "--".as_ref(), point.as_os_str()],
            None,
        )
    }
}

/// [`Fusermount3::mount`] with the helper program named, so a test can stand one in.
fn mount_via(
    program: &std::ffi::OsStr,
    point: &Path,
    options: MountOptions,
) -> Result<File, MountError> {
    {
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
        Fusermount3::run(
            program,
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
}

#[cfg(test)]
mod tests {
    //! The fd-passing path (card #1942, Q12), against a stand-in helper: a script that
    //! does what `fusermount3` does over `_FUSE_COMMFD`, minus the mount. It needs
    //! `python3` for `socket.send_fds`; without it the tests say so and pass.
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    const OPTS: MountOptions = MountOptions { read_only: true };

    /// Writes `body` as an executable Python script; `None` when `python3` is missing.
    fn helper(tag: &str, body: &str) -> Option<PathBuf> {
        if Command::new("python3").arg("-V").output().is_err() {
            println!("SKIPPED: needs python3 to pass a descriptor");
            return None;
        }
        let path =
            std::env::temp_dir().join(format!("rusty_fuse-fm3-{}-{tag}", std::process::id()));
        let mut f = File::create(&path).expect("script");
        write!(f, "#!/usr/bin/env python3\nimport os, socket, sys\n{body}").expect("write");
        drop(f);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        Some(path)
    }

    const SEND: &str = "s = socket.socket(fileno=int(os.environ['_FUSE_COMMFD']))\n";

    #[test]
    fn receives_the_descriptor_the_helper_sends() {
        let body = format!(
            "{SEND}r, w = os.pipe()\nos.write(w, b'hello')\nsocket.send_fds(s, [b'\\0'], [r])\n"
        );
        let Some(script) = helper("ok", &body) else {
            return;
        };
        let mut file = mount_via(script.as_ref(), Path::new("/x"), OPTS).expect("mount");
        let mut got = [0u8; 5];
        std::io::Read::read_exact(&mut file, &mut got).expect("read");
        assert_eq!(
            &got, b"hello",
            "the received descriptor is the one the helper sent"
        );
        let _ = std::fs::remove_file(script);
    }

    #[test]
    fn passes_the_mount_options_and_point_to_the_helper() {
        // Echo argv back as the payload of a pipe, and check it.
        let body = format!(
            "{SEND}r, w = os.pipe()\nos.write(w, ' '.join(sys.argv[1:]).encode())\nos.close(w)\nsocket.send_fds(s, [b'\\0'], [r])\n"
        );
        let Some(script) = helper("argv", &body) else {
            return;
        };
        let mut file = mount_via(script.as_ref(), Path::new("/mnt/p"), OPTS).expect("mount");
        let mut said = String::new();
        std::io::Read::read_to_string(&mut file, &mut said).expect("read");
        assert_eq!(
            said,
            "-o ro,nosuid,nodev,fsname=rusty_fuse,subtype=rusty_fuse -- /mnt/p"
        );
        let _ = std::fs::remove_file(script);
    }

    #[test]
    fn a_helper_that_exits_without_a_descriptor_is_an_error() {
        let Some(script) = helper("none", "pass\n") else {
            return;
        };
        let err = mount_via(script.as_ref(), Path::new("/x"), OPTS).expect_err("no fd");
        assert!(
            matches!(err, MountError::Helper(ref m) if m.contains("no descriptor")),
            "{err}"
        );
        let _ = std::fs::remove_file(script);
    }

    #[test]
    fn a_failing_helper_reports_its_stderr() {
        let Some(script) = helper(
            "fail",
            "sys.stderr.write('denied by test\\n')\nsys.exit(1)\n",
        ) else {
            return;
        };
        let err = mount_via(script.as_ref(), Path::new("/x"), OPTS).expect_err("fails");
        assert!(
            matches!(err, MountError::Helper(ref m) if m.contains("denied by test")),
            "{err}"
        );
        let _ = std::fs::remove_file(script);
    }

    #[test]
    fn a_missing_helper_is_an_error_not_a_panic() {
        let err = mount_via("/nonexistent/fusermount3".as_ref(), Path::new("/x"), OPTS)
            .expect_err("missing");
        assert!(matches!(err, MountError::Helper(_)), "{err}");
    }
}
