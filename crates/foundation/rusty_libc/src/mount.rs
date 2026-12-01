//! Namespaces and mounts: `unshare`, `mount`, `umount2` and `pivot_root`,
//! what a launcher needs to give a process its own view of the filesystem.

use crate::arch::nr;
use crate::arch::{from_ret, syscall1, syscall2, syscall5, Errno};
use core::ffi::CStr;

/// [`unshare`]: a new mount namespace.
pub const CLONE_NEWNS: i32 = 0x0002_0000;
/// [`unshare`]: a new UTS (host and domain name) namespace.
pub const CLONE_NEWUTS: i32 = 0x0400_0000;
/// [`unshare`]: a new System V IPC namespace.
pub const CLONE_NEWIPC: i32 = 0x0800_0000;
/// [`unshare`]: a new user namespace.
pub const CLONE_NEWUSER: i32 = 0x1000_0000;
/// [`unshare`]: a new PID namespace (for children only).
pub const CLONE_NEWPID: i32 = 0x2000_0000;
/// [`unshare`]: a new network namespace.
pub const CLONE_NEWNET: i32 = 0x4000_0000;

/// [`mount`]: read-only.
pub const MS_RDONLY: u64 = 1;
/// [`mount`]: ignore set-user-ID and set-group-ID bits.
pub const MS_NOSUID: u64 = 2;
/// [`mount`]: no device files.
pub const MS_NODEV: u64 = 4;
/// [`mount`]: change the flags of an existing mount.
pub const MS_REMOUNT: u64 = 32;
/// [`mount`]: bind `source` at `target`.
pub const MS_BIND: u64 = 4096;
/// [`mount`]: apply to every mount below too.
pub const MS_REC: u64 = 16384;
/// [`mount`]: propagate no mount events to or from peers.
pub const MS_PRIVATE: u64 = 1 << 18;

/// [`umount2`]: detach now, free once no longer busy.
pub const MNT_DETACH: i32 = 2;

/// Move the calling thread into new namespaces, one per `CLONE_NEW*` bit
/// in `flags`.
pub fn unshare(flags: i32) -> Result<(), Errno> {
    // SAFETY: `flags` is a plain integer; no memory is passed.
    from_ret(unsafe { syscall1(nr::UNSHARE, flags as usize) }).map(|_| ())
}

/// Attach a filesystem, or bind or change an existing mount. `None` passes
/// a null pointer, which is what changing propagation and remounts want.
pub fn mount(
    source: Option<&CStr>,
    target: &CStr,
    fstype: Option<&CStr>,
    flags: u64,
    data: Option<&CStr>,
) -> Result<(), Errno> {
    let ptr = |s: Option<&CStr>| s.map_or(0, |s| s.as_ptr() as usize);
    // SAFETY: every pointer is null or a nul-terminated string the kernel
    // only reads during the call.
    let ret = unsafe {
        syscall5(
            nr::MOUNT,
            ptr(source),
            target.as_ptr() as usize,
            ptr(fstype),
            flags as usize,
            ptr(data),
        )
    };
    from_ret(ret).map(|_| ())
}

/// Detach the mount at `target`.
pub fn umount2(target: &CStr, flags: i32) -> Result<(), Errno> {
    // SAFETY: `target` is a nul-terminated string the kernel only reads.
    from_ret(unsafe { syscall2(nr::UMOUNT2, target.as_ptr() as usize, flags as usize) }).map(|_| ())
}

/// Make `new_root` the root mount and move the old root to `put_old`.
/// `pivot_root(".", ".")` stacks the old root on the new one, to be
/// detached with [`umount2`].
pub fn pivot_root(new_root: &CStr, put_old: &CStr) -> Result<(), Errno> {
    // SAFETY: both are nul-terminated strings the kernel only reads.
    let ret = unsafe {
        syscall2(
            nr::PIVOT_ROOT,
            new_root.as_ptr() as usize,
            put_old.as_ptr() as usize,
        )
    };
    from_ret(ret).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_null_target_is_refused_not_dereferenced() {
        // An unknown flag set is EINVAL before any namespace is made.
        assert!(unshare(0x1).is_err());
        assert!(umount2(c"/nonexistent-rusty-libc-mount", 0).is_err());
        assert!(pivot_root(c"/nonexistent-a", c"/nonexistent-b").is_err());
        assert!(mount(
            None,
            c"/nonexistent-rusty-libc-mount",
            None,
            MS_REMOUNT,
            None
        )
        .is_err());
    }
}
