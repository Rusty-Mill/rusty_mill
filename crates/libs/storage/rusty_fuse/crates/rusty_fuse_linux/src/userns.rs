//! Mounting without `fusermount3` or root: a helper process in a fresh user and
//! mount namespace (D15 replacement 2, D21).
//!
//! A mount made in a user namespace is visible only inside it, so the helper
//! stays alive to hold the namespace; the caller serves the `/dev/fuse`
//! descriptor the helper passes back. See [`UserNs`] for what that means.

use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use rusty_libc::mount::{
    mount, umount2, unshare, CLONE_NEWNS, CLONE_NEWUSER, MS_NODEV, MS_NOSUID, MS_RDONLY,
};
use rusty_libc::{fd, process, socket, wait, Errno};

use crate::mounter::{c_path, Fusermount3, MountError, MountOptions, Mounter};

/// Why the helper failed, in the order it tries: byte 0 of its reply.
const STAGES: [&str; 7] = [
    "unshare(CLONE_NEWUSER|CLONE_NEWNS)",
    "write /proc/self/setgroups",
    "write /proc/self/uid_map",
    "write /proc/self/gid_map",
    "open /dev/fuse",
    "mount(2) in the user namespace",
    "close_range",
];

/// The helper process and the socket that controls it.
struct Holder {
    pid: i32,
    ctl: UnixStream,
}

impl Drop for Holder {
    /// Ends the helper (it exits when the socket closes) and reaps it.
    fn drop(&mut self) {
        let _ = self.ctl.shutdown(Shutdown::Both);
        let _ = wait::waitpid(self.pid, 0);
    }
}

/// Mounts inside a new user and mount namespace, with no setuid helper and no
/// root. The kernel must allow unprivileged user namespaces; Ubuntu 23.10+
/// restricts them by default (`kernel.apparmor_restrict_unprivileged_userns`),
/// which makes [`Mounter::mount`] fail (Q11).
///
/// **Limits**
/// - The mount exists only in the helper's namespace. Other processes see an
///   empty directory. Reach the files through [`UserNs::root`]
///   (`/proc/<pid>/root`, allowed for the same user) or by joining the namespace
///   (`nsenter -U -m -t <pid>`).
/// - Files show as owned by uid 0 and gid 0 (the namespace's root).
/// - It forks without `exec`, so the helper copies this process's memory
///   lazily. It touches no lock and allocates nothing, so a threaded caller is
///   safe.
/// - One helper process per mount. Clones share it: keep a clone to call
///   [`UserNs::root`] after handing the mounter to [`crate::mount_ro`].
#[derive(Clone, Default)]
pub struct UserNs {
    holder: Arc<Mutex<Option<Holder>>>,
}

impl UserNs {
    /// The root of the namespace the mount lives in, while it is mounted:
    /// `<root>/<mount point>` is the mounted filesystem.
    #[must_use]
    pub fn root(&self) -> Option<PathBuf> {
        let held = self.holder.lock().unwrap_or_else(PoisonError::into_inner);
        held.as_ref()
            .map(|h| PathBuf::from(format!("/proc/{}/root", h.pid)))
    }
}

/// Writes `fd=<fd>,rootmode=40000,user_id=0,group_id=0` and a NUL into `buf`
/// without allocating; the ids are the namespace's root.
fn data(fd: i32, buf: &mut [u8; 64]) -> &CStr {
    let mut digits = [0u8; 10];
    let (mut n, mut at) = (fd.unsigned_abs(), digits.len());
    loop {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let parts: [&[u8]; 3] = [
        b"fd=",
        &digits[at..],
        b",rootmode=40000,user_id=0,group_id=0\0",
    ];
    let mut len = 0;
    for part in parts {
        buf[len..len + part.len()].copy_from_slice(part);
        len += part.len();
    }
    CStr::from_bytes_with_nul(&buf[..len]).unwrap_or(c"")
}

fn put(path: &CStr, text: &[u8]) -> Result<(), Errno> {
    let file = fd::open(path, fd::O_WRONLY, 0)?;
    let done = fd::write_all(file, text);
    let _ = fd::close(file);
    done
}

/// Everything the helper needs, built before the fork: the child may not allocate.
struct Plan {
    setgroups: &'static CStr,
    uid_map: &'static CStr,
    gid_map: &'static CStr,
    dev: &'static CStr,
    uid_text: Vec<u8>,
    gid_text: Vec<u8>,
    point: CString,
    flags: u64,
}

/// The helper: runs in the forked child, never returns. Sends `[stage, errno]`
/// on failure, or `[0, 0]` with the new `/dev/fuse` descriptor on success, then
/// waits on `ctl` for `U` (unmount) or end of file (exit).
fn helper(plan: &Plan, ctl: i32) -> ! {
    let reply = |stage: u8, errno: Errno, device: &[i32]| {
        let _ = socket::send_with_fds(ctl, &[stage, errno.code() as u8], device, 0);
    };
    let step = |stage: u8, done: Result<(), Errno>| {
        if let Err(errno) = done {
            reply(stage + 1, errno, &[]);
            process::exit_group(1);
        }
    };
    // Keep stdio and `ctl`: the caller's other descriptors, and its end of
    // `ctl`, would otherwise keep this process alive after the caller dies.
    // Without `close_range` (before Linux 5.9, or denied) that cannot be
    // guaranteed, so the helper refuses to go on.
    step(6, fd::close_range(3, (ctl - 1) as u32, 0));
    step(6, fd::close_range((ctl + 1) as u32, u32::MAX, 0));
    step(0, unshare(CLONE_NEWUSER | CLONE_NEWNS));
    step(1, put(plan.setgroups, b"deny"));
    step(2, put(plan.uid_map, &plan.uid_text));
    step(3, put(plan.gid_map, &plan.gid_text));
    let device = match fd::open(plan.dev, fd::O_RDWR, 0) {
        Ok(device) => device,
        Err(errno) => {
            reply(5, errno, &[]);
            process::exit_group(1)
        }
    };
    let mut buf = [0u8; 64];
    step(
        5,
        mount(
            Some(c"rusty_fuse"),
            &plan.point,
            Some(c"fuse.rusty_fuse"),
            plan.flags,
            Some(data(device, &mut buf)),
        ),
    );
    reply(0, Errno(0), &[device]);
    let _ = fd::close(device);
    let mut byte = [0u8; 1];
    loop {
        match fd::read(ctl, &mut byte) {
            Ok(1) if byte[0] == b'U' => match umount2(&plan.point, 0) {
                Ok(()) => {
                    let _ = fd::write_all(ctl, &[0]);
                    process::exit_group(0)
                }
                Err(errno) => {
                    let _ = fd::write_all(ctl, &[errno.code() as u8]);
                }
            },
            Err(Errno::EINTR) => {}
            _ => process::exit_group(0),
        }
    }
}

impl Mounter for UserNs {
    fn mount(&self, point: &Path, options: MountOptions) -> Result<File, MountError> {
        let mut held = self.holder.lock().unwrap_or_else(PoisonError::into_inner);
        if held.is_some() {
            return Err(MountError::Helper("already mounted".to_owned()));
        }
        let plan = Plan {
            setgroups: c"/proc/self/setgroups",
            uid_map: c"/proc/self/uid_map",
            gid_map: c"/proc/self/gid_map",
            dev: c"/dev/fuse",
            uid_text: format!("0 {} 1\n", process::getuid()).into_bytes(),
            gid_text: format!("0 {} 1\n", process::getgid()).into_bytes(),
            point: c_path(point)?,
            flags: MS_NOSUID | MS_NODEV | if options.read_only { MS_RDONLY } else { 0 },
        };
        let io = |e: std::io::Error| MountError::Helper(e.to_string());
        let (ours, theirs) = UnixStream::pair().map_err(io)?;
        // SAFETY: the child calls only raw system calls on memory prepared
        // above and never returns (`helper` ends in `exit_group`), so a lock
        // held by another thread of this process cannot be reached.
        #[allow(unsafe_code)]
        let pid = unsafe { process::fork() }.map_err(|errno| MountError::Sys {
            what: "fork",
            errno,
        })?;
        if pid == 0 {
            helper(&plan, theirs.as_raw_fd());
        }
        drop(theirs);
        let holder = Holder { pid, ctl: ours };
        let mut said = [0u8; 2];
        let got = socket::recv_with_fds(holder.ctl.as_raw_fd(), &mut said, 0).map_err(|errno| {
            MountError::Sys {
                what: "recvmsg",
                errno,
            }
        })?;
        let [stage, errno] = said;
        if stage != 0 {
            return Err(MountError::Sys {
                what: STAGES[usize::from(stage) - 1],
                errno: Errno(i32::from(errno)),
            });
        }
        let [raw] = got.fds() else {
            return Err(MountError::Helper(
                "user namespace helper sent no descriptor".to_owned(),
            ));
        };
        // SAFETY: `raw` was just received over SCM_RIGHTS, is a descriptor this
        // process owns, and nothing else holds or will close it.
        #[allow(unsafe_code)]
        let device = unsafe { File::from_raw_fd(*raw) };
        *held = Some(holder);
        Ok(device)
    }

    fn unmount(&self, _point: &Path) -> Result<(), MountError> {
        let mut held = self.holder.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(holder) = held.as_mut() else {
            return Ok(());
        };
        let mut reply = [0u8; 1];
        let asked = holder
            .ctl
            .write_all(b"U")
            .and_then(|()| holder.ctl.read_exact(&mut reply));
        match (asked, reply[0]) {
            // Unmounted, or the helper is already gone and took the mount with it.
            (Err(_), _) | (Ok(()), 0) => {
                *held = None;
                Ok(())
            }
            (Ok(()), errno) => Err(MountError::Sys {
                what: "umount2",
                errno: Errno(i32::from(errno)),
            }),
        }
    }
}

/// Prefers [`UserNs`] and falls back to [`Fusermount3`] when the namespace
/// path fails (restricted kernel, no `/dev/fuse` access in the namespace).
///
/// The two differ in who sees the mount: a [`UserNs`] mount is private to its
/// namespace, a `fusermount3` one is global. Use [`Auto::userns`] and
/// [`Auto::fell_back`] to tell which you got.
#[derive(Clone, Default)]
pub struct Auto {
    userns: UserNs,
    /// While mounted: whether `fusermount3` made the mount.
    active: Arc<Mutex<Option<bool>>>,
}

impl Auto {
    /// The namespace mounter tried first.
    #[must_use]
    pub fn userns(&self) -> &UserNs {
        &self.userns
    }

    /// Whether the current mount was made by `fusermount3`.
    #[must_use]
    pub fn fell_back(&self) -> bool {
        let active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        *active == Some(true)
    }
}

impl Mounter for Auto {
    fn mount(&self, point: &Path, options: MountOptions) -> Result<File, MountError> {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        if active.is_some() {
            return Err(MountError::Helper("already mounted".to_owned()));
        }
        let (device, fell_back) = match self.userns.mount(point, options) {
            Ok(device) => (device, false),
            Err(_) => (Fusermount3.mount(point, options)?, true),
        };
        *active = Some(fell_back);
        Ok(device)
    }

    fn unmount(&self, point: &Path) -> Result<(), MountError> {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(fell_back) = *active else {
            return Ok(());
        };
        match fell_back {
            true => Fusermount3.unmount(point),
            false => self.userns.unmount(point),
        }?;
        *active = None;
        Ok(())
    }
}
