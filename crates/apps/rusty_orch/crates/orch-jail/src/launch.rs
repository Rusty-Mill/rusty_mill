//! What `lel-jail` does between the mux's fork and the agent's exec.
//!
//! The order is the v0 contract (LEL D107): validate the spec, require the
//! slot lock (fd 3) and the ACP socket (fd 4), join the session's cgroup,
//! close every other descriptor, pin every root, the cwd and the token with
//! an `O_PATH` descriptor and check the token is out of reach on what those
//! descriptors are, read the token through its descriptor, enter the
//! namespaces whose root holds only those pinned objects ([`crate::ns`],
//! #1412), split into the launcher, the PID namespace's init and the agent
//! ([`crate::init`]), then, in the agent, hand off to rusty_sandbox's helper with `/proc/self/fd/N`
//! for each root and the status file. The
//! helper's Landlock rules then land on the pinned objects, which no later
//! rename or symlink, by a confined peer or anyone else, can redirect. It
//! sets rlimits, Landlock and seccomp and execs. Any failure stops before
//! the exec: nothing runs unconfined.

use std::os::fd::IntoRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use crate::spec::{JailSpec, Resolved};

/// `O_PATH` (Linux, the same value on every architecture this builds for):
/// a handle for the object itself, usable as a path through procfs.
const O_PATH: i32 = 0o10_000_000;

/// The slot lock the cgroup holder shares (design §2 step 4).
pub const SLOT_FD: i32 = 3;
/// The agent's end of the ACP socketpair; orch keeps the other end.
pub const ACP_FD: i32 = 4;

/// Confines this process per the spec at `path` and execs the agent.
///
/// Returns only on failure, with the reason. A failure after the spec is
/// parsed is also written to its status file (the helper writes its own).
#[must_use]
pub fn launch(path: &Path) -> String {
    launch_with(path, || {})
}

/// [`launch`], calling `before_handoff` once every path is pinned and
/// checked and just before the namespaces are entered: the seam the swap
/// tests pause in.
#[doc(hidden)]
#[must_use]
pub fn launch_with(path: &Path, before_handoff: impl FnOnce()) -> String {
    let spec = match read_spec(path) {
        Ok(spec) => spec,
        Err(error) => return error,
    };
    let status = match guard_fds(&spec).and_then(|()| pin_status(spec.status())) {
        Ok(status) => status,
        Err(error) => return report(spec.status(), error),
    };
    match prepare(&spec, before_handoff) {
        Ok((spec, token)) => {
            let request = spec.with_status(status).helper_request(token);
            rusty_sandbox::run_helper(&request.encode()).to_string()
        }
        Err(error) => report(&status, error),
    }
}

/// Writes `error` to the status file and hands it back.
fn report(status: &Path, error: String) -> String {
    match std::fs::write(status, &error) {
        Ok(()) => error,
        Err(write) => format!("{error} (and the status file: {write})"),
    }
}

fn read_spec(path: &Path) -> Result<JailSpec, String> {
    let json =
        std::fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    JailSpec::parse(&json)
}

/// The fd rule and the cgroup, before anything else is opened.
fn guard_fds(spec: &JailSpec) -> Result<(), String> {
    keep_inherited(SLOT_FD, "slot lock")?;
    keep_inherited(ACP_FD, "ACP socket")?;
    join_cgroup(spec.cgroup())?;
    close_others()
}

/// Opens the status file once, so its handle reaches it after the
/// namespace hides its path. Close-on-exec: gone when the agent starts.
fn pin_status(status: &Path) -> Result<PathBuf, String> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(status)
        .map_err(|e| format!("opening the status file {}: {e}", status.display()))?;
    Ok(PathBuf::from(format!(
        "/proc/self/fd/{}",
        file.into_raw_fd()
    )))
}

/// Every step after the fd rule and before the helper; returns the
/// resolved spec, which is what the helper is given, and the token's value.
/// The checks run on the host, where owners read true; the namespaces
/// come last.
fn prepare(
    spec: &JailSpec,
    before_handoff: impl FnOnce(),
) -> Result<(JailSpec, Option<String>), String> {
    let resolver = resolver_dir();
    let spec = spec.resolve_roots(pin, |p: &Path| pin_read(p, resolver.as_deref()))?;
    let token = spec.token().map(|t| read_token(&t.file)).transpose()?;
    before_handoff();
    // Before any namespace: the forwarder keeps the host's network.
    let net = spec
        .net()
        .map(|net| crate::net::spawn(net).map(|end| (net, end)))
        .transpose()?;
    crate::ns::isolate(spec.binds())?;
    let spec = match spec.cwd_pin() {
        Some(cwd) => {
            let handle = crate::ns::enter_cwd(cwd)?;
            spec.with_cwd(handle)
        }
        None => spec,
    };
    // Only the agent comes back: the launcher and the jail's init wait.
    crate::init::split(net)?;
    Ok((spec, token))
}

/// Opens `path` once, as an `O_PATH` descriptor kept until the agent's exec
/// (it is close-on-exec), and judges it by what that descriptor is: its
/// link in `/proc/self/fd` names the object it holds, which no later rename
/// or symlink changes. The handle given back is that link, so the helper
/// opens the same object. Refused unless no one but root and this user owns
/// a part of its path, and no directory above it is writable by anyone else
/// unless sticky.
fn pin(path: &Path) -> Result<Resolved, String> {
    let pinned = pin_path(path)?;
    owned_path(path, &pinned.real, None)?;
    Ok(pinned)
}

/// [`pin`] for a read root. The one difference (LEL
/// `lel:1318:jail-reads-resolver-config`): when the root resolves to exactly
/// `resolver`, the directory of the resolver config,
/// that directory alone may belong to a system account (see [`part_ok`]).
/// systemd-resolved owns its runtime directory, and without it the agent
/// can't resolve its model's host.
fn pin_read(path: &Path, resolver: Option<&Path>) -> Result<Resolved, String> {
    let pinned = pin_path(path)?;
    let exempt = resolver.filter(|r| *r == pinned.real.as_path());
    owned_path(path, &pinned.real, exempt)?;
    Ok(pinned)
}

/// The `O_PATH` pin and its `/proc/self/fd` link, before any owner check.
fn pin_path(path: &Path) -> Result<Resolved, String> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_PATH)
        .open(path)
        .map_err(|e| format!("opening {}: {e}", path.display()))?;
    let handle = PathBuf::from(format!("/proc/self/fd/{}", file.into_raw_fd()));
    let real = std::fs::read_link(&handle)
        .map_err(|e| format!("resolving {} ({}): {e}", path.display(), handle.display()))?;
    if !real.is_absolute() {
        return Err(format!("{} resolves to {}", path.display(), real.display()));
    }
    Ok(Resolved { real, handle })
}

/// The directory of `/etc/resolv.conf`'s real path, worked out here rather
/// than taken from the spec, so no spec can name another exempt path.
fn resolver_dir() -> Option<PathBuf> {
    let real = std::fs::canonicalize("/etc/resolv.conf").ok()?;
    real.parent().map(Path::to_path_buf)
}

fn owned_path(path: &Path, real: &Path, exempt: Option<&Path>) -> Result<(), String> {
    let me = rusty_libc::process::geteuid();
    for part in real.ancestors() {
        let meta = std::fs::symlink_metadata(part)
            .map_err(|e| format!("checking {}: {e}", part.display()))?;
        let seen = Part {
            symlink: meta.file_type().is_symlink(),
            uid: meta.uid(),
            mode: meta.mode(),
        };
        if !part_ok(part, real, seen, me, exempt) {
            return Err(format!(
                "{} resolves through {}, which another user could replace",
                path.display(),
                part.display()
            ));
        }
    }
    Ok(())
}

/// The highest uid taken as a system account (the usual `SYS_UID_MAX`).
const SYS_UID_MAX: u32 = 999;

/// What [`part_ok`] needs of one part of a resolved path.
#[derive(Debug, Clone, Copy)]
struct Part {
    symlink: bool,
    uid: u32,
    mode: u32,
}

/// Whether `part` of the resolved path `real` is safe: no symlink, owned
/// by root or `me`, and, above `real`, writable by no one else unless
/// sticky (ADR-0022). The one exception (LEL
/// `lel:1318:jail-reads-resolver-config`) is `real` itself when it is `exempt`,
/// the resolver directory of a read root: it may belong to a
/// system account (uid 1 to [`SYS_UID_MAX`]) if no group or other can write
/// it. Its ancestors keep the full rule.
fn part_ok(part: &Path, real: &Path, seen: Part, me: u32, exempt: Option<&Path>) -> bool {
    if seen.symlink {
        return false;
    }
    if part == real && exempt == Some(real) {
        let owner_ok = seen.uid == 0 || seen.uid == me || (1..=SYS_UID_MAX).contains(&seen.uid);
        return owner_ok && seen.mode & 0o022 == 0;
    }
    let swappable = part != real && seen.mode & 0o022 != 0 && seen.mode & 0o1000 == 0;
    [0, me].contains(&seen.uid) && !swappable
}

/// Fails closed when `fd` is missing, and clears close-on-exec so the agent
/// inherits it through the helper's exec.
fn keep_inherited(fd: i32, what: &str) -> Result<(), String> {
    use rusty_libc::fd::{fcntl, F_GETFD, F_SETFD};
    fcntl(fd, F_GETFD, 0).map_err(|e| format!("fd {fd} ({what}) is not open: {e}"))?;
    fcntl(fd, F_SETFD, 0).map_err(|e| format!("fd {fd} ({what}): clearing close-on-exec: {e}"))?;
    Ok(())
}

/// Moves this process, and so everything the agent starts, into the
/// session's cgroup, which orch kills and the holder waits on (design §3).
fn join_cgroup(cgroup: &Path) -> Result<(), String> {
    let procs = cgroup.join("cgroup.procs");
    std::fs::write(&procs, std::process::id().to_string())
        .map_err(|e| format!("joining the cgroup {}: {e}", cgroup.display()))
}

/// Closes everything above fd 4 (design §4: the agent keeps 0-4 only).
fn close_others() -> Result<(), String> {
    rusty_libc::fd::close_range(5, u32::MAX, 0)
        .map_err(|e| format!("closing descriptors above {ACP_FD}: {e}"))
}

fn read_token(file: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(file)
        .map_err(|e| format!("checking the token {}: {e}", file.display()))?;
    // A second name could put the same file inside a root.
    if meta.nlink() != 1 {
        return Err(format!("the token {} has other links", file.display()));
    }
    let raw = std::fs::read_to_string(file)
        .map_err(|e| format!("reading the token {}: {e}", file.display()))?;
    let token = raw.trim_end_matches(['\r', '\n']);
    if token.is_empty() {
        return Err(format!("the token {} is empty", file.display()));
    }
    Ok(token.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 1000;
    const RESOLVE: &str = "/run/systemd/resolve";

    fn part(uid: u32, mode: u32) -> Part {
        Part {
            symlink: false,
            uid,
            mode,
        }
    }

    #[test]
    fn only_the_resolver_dir_of_a_read_root_may_belong_to_a_system_account() {
        let real = Path::new(RESOLVE);
        let resolved = part(193, 0o40755); // systemd-resolve, drwxr-xr-x
        assert!(
            part_ok(real, real, resolved, ME, Some(real)),
            "the exception"
        );
        // Not exempt: a write root, the cwd, the token, or any other read root.
        assert!(!part_ok(real, real, resolved, ME, None));
        let other = Path::new("/run/other");
        assert!(
            !part_ok(other, other, resolved, ME, Some(real)),
            "another path"
        );
        // A login user, or a dir its group or others can write, is refused.
        assert!(!part_ok(real, real, part(1001, 0o40755), ME, Some(real)));
        assert!(!part_ok(real, real, part(193, 0o40775), ME, Some(real)));
        assert!(!part_ok(real, real, part(193, 0o40757), ME, Some(real)));
        let link = Part {
            symlink: true,
            ..resolved
        };
        assert!(!part_ok(real, real, link, ME, Some(real)), "a symlink");
    }

    #[test]
    fn the_resolver_dir_s_ancestors_keep_the_full_rule() {
        let real = Path::new(RESOLVE);
        let above = Path::new("/run/systemd");
        assert!(part_ok(above, real, part(0, 0o40755), ME, Some(real)));
        assert!(
            !part_ok(above, real, part(193, 0o40755), ME, Some(real)),
            "system-owned"
        );
        assert!(
            !part_ok(above, real, part(0, 0o40777), ME, Some(real)),
            "world-writable"
        );
        assert!(
            part_ok(Path::new("/tmp"), real, part(0, 0o41777), ME, Some(real)),
            "sticky"
        );
    }

    #[test]
    fn the_rule_without_the_exception_is_unchanged() {
        let real = Path::new("/srv/wt");
        assert!(part_ok(real, real, part(ME, 0o40755), ME, None));
        assert!(
            part_ok(real, real, part(0, 0o40777), ME, None),
            "the root itself may be writable"
        );
        assert!(
            !part_ok(real, real, part(193, 0o40755), ME, None),
            "system account"
        );
        assert!(!part_ok(
            Path::new("/srv"),
            real,
            part(0, 0o40775),
            ME,
            None
        ));
    }
}
