//! The jail's namespaces (LEL #1412; 726-sandbox-design.md §9 step 1).
//!
//! `lel-jail` moves into new user, mount, IPC, UTS and PID namespaces and makes
//! a root that holds only its roots and the cwd, each bound from the object
//! it pinned and checked, at the path it resolved to. Nothing else exists
//! inside, so the mux socket's path, the token file and orch's signing key
//! are absent, not merely refused (mux-hosted-agents-design.md §4). Landlock
//! and seccomp still decide what the agent may do with what it sees (D107).
//!
//! The user namespace maps only this user, to itself, so files keep their
//! owners. The PID namespace takes effect from the next child on, which
//! [`crate::init::split`] makes. The network stays the host's until
//! gateway-only egress lands with its model route (D290).

use std::ffi::CString;
use std::os::fd::IntoRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

use rusty_libc::mount::{
    mount, pivot_root, umount2, unshare, CLONE_NEWIPC, CLONE_NEWNS, CLONE_NEWPID, CLONE_NEWUSER,
    CLONE_NEWUTS, MNT_DETACH, MS_BIND, MS_NODEV, MS_NOSUID, MS_PRIVATE, MS_RDONLY, MS_REC,
    MS_REMOUNT,
};

use crate::spec::Bind;

/// `O_PATH`, as in [`crate::launch`].
const O_PATH: i32 = 0o10_000_000;

/// Where the new root is built: a tmpfs mounted over this directory, seen
/// only inside the new mount namespace.
const STAGE: &str = "/tmp";
/// Always bound: the helper reaches every pinned object through
/// `/proc/self/fd`. Landlock still refuses it to the agent unless it is a
/// root.
const PROC: &str = "/proc";
/// Device nodes every jail gets read and write access to (D351): shells
/// and test runners redirect to `/dev/null` and read `/dev/zero`.
pub const DEV_WRITE: [&str; 3] = ["/dev/null", "/dev/zero", "/dev/full"];
/// Device nodes every jail gets read access to (D351). Nothing else under
/// `/dev` exists inside.
pub const DEV_READ: [&str; 2] = ["/dev/random", "/dev/urandom"];

/// Enters the namespaces and makes the root that `binds` describe; returns
/// with this process inside it, its cwd at `/`.
///
/// # Errors
/// Any step that fails, with its context. The process is then half set up
/// and must not exec the agent.
pub fn isolate(binds: &[Bind]) -> Result<(), String> {
    enter()?;
    build(Path::new(STAGE), binds)?;
    switch(Path::new(STAGE))
}

/// New namespaces, this user mapped to itself, and no mount event shared
/// with the host in either direction.
fn enter() -> Result<(), String> {
    let (uid, gid) = (
        rusty_libc::process::geteuid(),
        rusty_libc::process::getegid(),
    );
    unshare(CLONE_NEWUSER | CLONE_NEWNS | CLONE_NEWIPC | CLONE_NEWUTS | CLONE_NEWPID)
        .map_err(|e| failed("creating the user, mount, IPC, UTS and PID namespaces", e))?;
    write("/proc/self/setgroups", "deny")?;
    write("/proc/self/uid_map", &format!("{uid} {uid} 1"))?;
    write("/proc/self/gid_map", &format!("{gid} {gid} 1"))?;
    // The first step that needs the new namespace's privileges, so the
    // first to fail where the host refuses them to unprivileged users.
    mount(None, c"/", None, MS_REC | MS_PRIVATE, None).map_err(|e| {
        failed("making the mounts private", e)
            + " (does the host allow unprivileged user namespaces? \
               kernel.unprivileged_userns_clone, kernel.apparmor_restrict_unprivileged_userns)"
    })
}

/// A tmpfs at `stage` with every bind, `/proc`, the device nodes, and a link for each name
/// that resolved elsewhere; then read-only.
fn build(stage: &Path, binds: &[Bind]) -> Result<(), String> {
    // Before the tmpfs covers `stage`, which may hold roots itself.
    let sources = plan(binds)?
        .into_iter()
        .map(|(real, pinned)| reopen(&real, &pinned).map(|source| (real, source)))
        .collect::<Result<Vec<_>, _>>()?;
    let at = c_path(stage)?;
    mount(
        Some(c"tmpfs"),
        &at,
        Some(c"tmpfs"),
        MS_NOSUID | MS_NODEV,
        Some(c"mode=0755"),
    )
    .map_err(|e| failed("mounting the jail's root", e))?;
    let mut bound: Vec<PathBuf> = Vec::new();
    for (real, source) in sources {
        let target = inside(stage, &real);
        if !bound.iter().any(|b| real.starts_with(b)) {
            mountpoint(&source, &target)?;
        }
        bind(&source, &target)?;
        bound.push(real);
    }
    for b in binds.iter().filter(|b| b.asked != b.real) {
        link(stage, &bound, &b.asked, &b.real)?;
    }
    mount(
        None,
        &at,
        None,
        MS_REMOUNT | MS_RDONLY | MS_NOSUID | MS_NODEV,
        None,
    )
    .map_err(|e| failed("making the jail's root read-only", e))
}

/// What to bind, `(where, from)`, parents before children so a nested
/// root lands on top of the one around it. Each place once; `/proc` and
/// the device nodes added unless they are roots.
fn plan(binds: &[Bind]) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    if let Some(b) = binds.iter().find(|b| b.real == Path::new("/")) {
        return Err(format!(
            "{} resolves to /, which would leave the jail nothing to hide",
            b.asked.display()
        ));
    }
    let mut plan: Vec<(PathBuf, PathBuf)> = binds
        .iter()
        .map(|b| (b.real.clone(), b.handle.clone()))
        .collect();
    plan.push((PathBuf::from(PROC), PathBuf::from(PROC)));
    for node in DEV_WRITE.iter().chain(&DEV_READ) {
        let node = device(Path::new(node))?;
        plan.push((node.clone(), node));
    }
    plan.sort_by(|a, b| a.0.cmp(&b.0));
    plan.dedup_by(|later, first| later.0 == first.0);
    Ok(plan)
}

/// `path`, if it is a character device. A missing or replaced node fails
/// the launch rather than leaving the agent without it (D351).
fn device(path: &Path) -> Result<PathBuf, String> {
    use std::os::unix::fs::FileTypeExt;
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| format!("device node {}: {e}", path.display()))?;
    if !meta.file_type().is_char_device() {
        return Err(format!("{} is not a character device", path.display()));
    }
    Ok(path.to_path_buf())
}

/// The pinned cwd, opened by its name inside the jail once the root is
/// switched, and checked to be the pinned directory. The agent then enters
/// it through this handle: a host process that renames a directory under a
/// bound root dissolves the bind on that name, so the name alone could
/// later lead elsewhere.
///
/// # Errors
/// It can't be opened, or isn't the pinned directory.
pub fn enter_cwd(cwd: &Bind) -> Result<PathBuf, String> {
    let handle = open_path(&cwd.real)?;
    same_object(&cwd.real, &handle, &cwd.handle)?;
    Ok(handle)
}

/// The pinned object again, opened by `real` in the new mount namespace:
/// the kernel binds only from mounts in the caller's own namespace, and the
/// pin was taken in the host's. Refused unless it is the same object
/// (device and inode), so a swap between the pin and the namespace's copy
/// of the host's mounts fails the launch instead of redirecting a bind.
fn reopen(real: &Path, pinned: &Path) -> Result<PathBuf, String> {
    if real == pinned {
        return Ok(real.to_path_buf());
    }
    let handle = open_path(real)?;
    same_object(real, &handle, pinned)?;
    Ok(handle)
}

/// An `O_PATH` descriptor for `path`, as a `/proc/self/fd/N` name; it
/// closes at the agent's exec.
fn open_path(path: &Path) -> Result<PathBuf, String> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_PATH)
        .open(path)
        .map_err(|e| format!("reopening {} in the jail's namespace: {e}", path.display()))?;
    Ok(PathBuf::from(format!(
        "/proc/self/fd/{}",
        file.into_raw_fd()
    )))
}

/// Refuses unless `handle` and `pinned` are the same object (device and
/// inode).
fn same_object(real: &Path, handle: &Path, pinned: &Path) -> Result<(), String> {
    let id = |p: &Path| {
        std::fs::metadata(p)
            .map(|m| (m.dev(), m.ino()))
            .map_err(|e| format!("checking {}: {e}", p.display()))
    };
    if id(handle)? != id(pinned)? {
        return Err(format!(
            "{} changed after it was checked; refusing the launch",
            real.display()
        ));
    }
    Ok(())
}

/// `path` under `stage`: absolute paths only, as the spec guarantees.
fn inside(stage: &Path, path: &Path) -> PathBuf {
    stage.join(path.strip_prefix("/").unwrap_or(path))
}

/// Creates `target` in the tmpfs, as a directory or an empty file to match
/// `source`. Only ever called on paths no bind covers, so it writes nothing
/// on the host.
fn mountpoint(source: &Path, target: &Path) -> Result<(), String> {
    let meta =
        std::fs::metadata(source).map_err(|e| format!("checking {}: {e}", source.display()))?;
    let made = if meta.is_dir() {
        std::fs::create_dir_all(target)
    } else {
        let parent = target.parent().unwrap_or(target);
        std::fs::create_dir_all(parent).and_then(|()| std::fs::File::create(target).map(drop))
    };
    made.map_err(|e| format!("making the mount point {}: {e}", target.display()))
}

fn bind(source: &Path, target: &Path) -> Result<(), String> {
    mount(
        Some(&c_path(source)?),
        &c_path(target)?,
        None,
        MS_BIND | MS_REC,
        None,
    )
    .map_err(|e| {
        failed(
            &format!("binding {} at {}", source.display(), target.display()),
            e,
        )
    })
}

/// Makes `asked` lead to `real` inside the jail, as it did outside: `/bin`
/// to `/usr/bin` on a merged-usr host. Skipped where `asked` falls inside a
/// bind (the host's own entry is there) or under a link already made, so
/// nothing is created through a bind or followed out of the tmpfs.
fn link(stage: &Path, bound: &[PathBuf], asked: &Path, real: &Path) -> Result<(), String> {
    if bound.iter().any(|b| asked.starts_with(b)) {
        return Ok(());
    }
    let mut at = stage.to_path_buf();
    let parts: Vec<Component<'_>> = asked.components().skip(1).collect();
    let Some((last, parents)) = parts.split_last() else {
        return Ok(());
    };
    for part in parents {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_dir() => {}
            Ok(_) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir(&at).map_err(|e| format!("making {}: {e}", at.display()))?
            }
            Err(e) => return Err(format!("checking {}: {e}", at.display())),
        }
    }
    at.push(last);
    if std::fs::symlink_metadata(&at).is_ok() {
        return Ok(());
    }
    std::os::unix::fs::symlink(real, &at)
        .map_err(|e| format!("linking {} to {}: {e}", asked.display(), real.display()))
}

/// Makes the tmpfs the root and drops the host's.
fn switch(stage: &Path) -> Result<(), String> {
    std::env::set_current_dir(stage).map_err(|e| format!("entering the jail's root: {e}"))?;
    pivot_root(c".", c".").map_err(|e| failed("switching to the jail's root", e))?;
    umount2(c".", MNT_DETACH).map_err(|e| failed("dropping the host's root", e))?;
    std::env::set_current_dir("/").map_err(|e| format!("entering /: {e}"))
}

fn write(path: &str, value: &str) -> Result<(), String> {
    std::fs::write(path, value).map_err(|e| format!("writing {path}: {e}"))
}

fn c_path(path: &Path) -> Result<CString, String> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| format!("{} contains a NUL", path.display()))
}

fn failed(what: &str, errno: rusty_libc::arch::Errno) -> String {
    format!("{what}: {}", std::io::Error::from(errno))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh directory for one test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lel-ns-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_cwd_is_entered_only_when_its_name_still_holds_the_pinned_directory() {
        let dir = scratch("cwd");
        let (work, other) = (dir.join("work"), dir.join("other"));
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let pinned = open_path(&work).unwrap();
        let bind = |real: &Path| Bind {
            asked: work.clone(),
            real: real.to_path_buf(),
            handle: pinned.clone(),
        };
        // Happy path: a handle to the same directory, under the /proc name
        // the helper chdirs through.
        let handle = enter_cwd(&bind(&work)).unwrap();
        assert!(handle.starts_with("/proc/self/fd/"), "{}", handle.display());
        let id = |p: &Path| std::fs::metadata(p).map(|m| (m.dev(), m.ino())).unwrap();
        assert_eq!(id(&handle), id(&work));
        // The name now leads to another directory: refused.
        let err = enter_cwd(&bind(&other)).unwrap_err();
        assert!(err.contains("changed after it was checked"), "{err}");
        // A swap after the pin: the name holds a new directory.
        std::fs::rename(&work, dir.join("moved")).unwrap();
        std::fs::create_dir(&work).unwrap();
        let err = enter_cwd(&bind(&work)).unwrap_err();
        assert!(err.contains("changed after it was checked"), "{err}");
        // The name is gone: refused, not skipped.
        std::fs::remove_dir(&work).unwrap();
        let err = enter_cwd(&bind(&work)).unwrap_err();
        assert!(err.contains("reopening"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn b(asked: &str, real: &str, handle: &str) -> Bind {
        Bind {
            asked: asked.into(),
            real: real.into(),
            handle: handle.into(),
        }
    }

    #[test]
    fn the_plan_binds_parents_first_each_place_once_and_always_proc_and_devices() {
        let plan = plan(&[
            b("/srv/wt/c", "/srv/wt/c", "/proc/self/fd/13"),
            b("/usr", "/usr", "/proc/self/fd/11"),
            b("/bin", "/usr/bin", "/proc/self/fd/12"),
            b("/srv/wt/c", "/srv/wt/c", "/proc/self/fd/14"),
        ])
        .unwrap();
        let places: Vec<_> = plan
            .iter()
            .map(|(at, from)| (at.to_str().unwrap(), from.to_str().unwrap()))
            .collect();
        assert_eq!(
            places,
            [
                ("/dev/full", "/dev/full"),
                ("/dev/null", "/dev/null"),
                ("/dev/random", "/dev/random"),
                ("/dev/urandom", "/dev/urandom"),
                ("/dev/zero", "/dev/zero"),
                ("/proc", "/proc"),
                ("/srv/wt/c", "/proc/self/fd/13"),
                ("/usr", "/proc/self/fd/11"),
                ("/usr/bin", "/proc/self/fd/12"),
            ]
        );
    }

    #[test]
    fn a_root_of_slash_is_refused() {
        let err = plan(&[b("/srv/all", "/", "/proc/self/fd/11")]).unwrap_err();
        assert!(err.contains("/srv/all"), "{err}");
    }

    #[test]
    fn a_proc_root_is_bound_once() {
        let plan = plan(&[b("/proc", "/proc", "/proc/self/fd/11")]).unwrap();
        let procs: Vec<_> = plan
            .iter()
            .filter(|(at, _)| at == Path::new("/proc"))
            .collect();
        assert_eq!(
            procs,
            [&(PathBuf::from("/proc"), PathBuf::from("/proc/self/fd/11"))]
        );
    }

    #[test]
    fn a_device_node_that_is_missing_or_not_a_device_fails_closed() {
        assert_eq!(
            device(Path::new("/dev/null")).unwrap(),
            Path::new("/dev/null")
        );
        let dir = scratch("dev");
        let err = device(&dir.join("null")).unwrap_err();
        assert!(err.contains("device node"), "{err}");
        std::fs::write(dir.join("null"), "").unwrap();
        let err = device(&dir.join("null")).unwrap_err();
        assert!(err.contains("not a character device"), "{err}");
        std::os::unix::fs::symlink("/dev/null", dir.join("link")).unwrap();
        let err = device(&dir.join("link")).unwrap_err();
        assert!(err.contains("not a character device"), "{err}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn links_are_made_in_the_tmpfs_only_and_never_through_a_bind_or_link() {
        let stage = std::env::temp_dir().join(format!("lel-ns-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&stage);
        std::fs::create_dir_all(stage.join("usr")).unwrap();
        let bound = [PathBuf::from("/usr")];
        // A merged-usr alias: linked.
        link(&stage, &bound, Path::new("/bin"), Path::new("/usr/bin")).unwrap();
        assert_eq!(
            std::fs::read_link(stage.join("bin")).unwrap(),
            Path::new("/usr/bin")
        );
        // Deeper: its parents are made as directories.
        link(
            &stage,
            &bound,
            Path::new("/home/u/.claude"),
            Path::new("/data/claude"),
        )
        .unwrap();
        assert!(stage.join("home/u").is_dir());
        // Inside a bind: nothing made.
        link(&stage, &bound, Path::new("/usr/x"), Path::new("/opt/x")).unwrap();
        assert!(std::fs::symlink_metadata(stage.join("usr/x")).is_err());
        // Under a link already made: not followed.
        link(
            &stage,
            &bound,
            Path::new("/bin/tool"),
            Path::new("/opt/tool"),
        )
        .unwrap();
        assert!(std::fs::symlink_metadata(stage.join("usr/tool")).is_err());
        // An existing entry is left alone.
        link(&stage, &bound, Path::new("/bin"), Path::new("/elsewhere")).unwrap();
        assert_eq!(
            std::fs::read_link(stage.join("bin")).unwrap(),
            Path::new("/usr/bin")
        );
        std::fs::remove_dir_all(&stage).unwrap();
    }
}
