//! Race-free opens below the mirrored root (Linux).
//!
//! The root is held as an open directory descriptor and every open walks the
//! relative path one component at a time with `openat(O_NOFOLLOW)`: a symlink
//! at any step, swapped in at any moment, makes the walk fail instead of
//! leaving the root. The kernel's `openat2(RESOLVE_BENEATH)` gives the same
//! guarantee in one call; the walk needs no syscall `rusty_libc` lacks and
//! works on every kernel (card #1940).
//!
//! Accepted limit: a writer who can rename a directory inside the root can move
//! an ancestor out of it while a walk is between two components; the open then
//! lands in that moved directory, whose contents were inside the root an
//! instant earlier. No symlink or `..` is involved, so `RESOLVE_BENEATH` would
//! not refuse it either. The mirror is not a boundary against such writers.

use std::ffi::CString;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};

use rusty_fuse::Errno;
use rusty_libc::fd::{self, O_CLOEXEC, O_CREAT, O_DIRECTORY, O_EXCL, O_NOFOLLOW, O_RDONLY, O_RDWR};

use crate::host;

/// How the final component is opened.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Mode {
    Read,
    ReadWrite,
    /// Read-write, created with `O_EXCL`: fails if the name exists.
    Create,
}

/// `O_PATH`: a descriptor for lookups only, so a directory needs search
/// (execute) permission to walk but no read permission. Same value on x86_64
/// and aarch64.
const O_PATH: i32 = 0o10_000_000;

/// Opens the directory at `path`, to hold as the root of later opens.
pub(crate) fn open_root(path: &Path) -> Result<File, Errno> {
    let path = CString::new(path.as_os_str().as_bytes()).map_err(|_| Errno::Inval)?;
    adopt(
        fd::open(&path, O_PATH | O_DIRECTORY | O_CLOEXEC, 0),
        Errno::NotDir,
    )
}

/// Fails closed unless `path` still names the directory `root` holds open, so
/// the held descriptor and path-based checks cannot refer to different trees.
///
/// # Errors
/// `Stale` when the root was moved or replaced, otherwise the mapped I/O error.
pub(crate) fn check_root(root: &File, path: &Path) -> Result<(), Errno> {
    let held = root.metadata().map_err(|e| host::errno(&e))?;
    let named = std::fs::metadata(path).map_err(|e| host::errno(&e))?;
    if (held.dev(), held.ino()) == (named.dev(), named.ino()) {
        Ok(())
    } else {
        Err(Errno::Stale)
    }
}

/// Opens `rel` below `root` without following a symlink at any component.
///
/// # Errors
/// `NotDir` when an ancestor is a symlink or not a directory, `Inval` when the
/// last component is a symlink or `rel` is not plain components, otherwise the
/// mapped OS error.
pub(crate) fn open(root: &File, rel: &Path, mode: Mode) -> Result<File, Errno> {
    let mut names = Vec::new();
    for part in rel.components() {
        match part {
            Component::Normal(name) => {
                names.push(CString::new(name.as_bytes()).map_err(|_| Errno::Inval)?)
            }
            _ => return Err(Errno::Inval),
        }
    }
    let (last, dirs) = names.split_last().ok_or(Errno::Inval)?;
    let mut held: Option<File> = None;
    for name in dirs {
        let at = held.as_ref().unwrap_or(root).as_raw_fd();
        let flags = O_PATH | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC;
        held = Some(adopt(fd::openat(at, name, flags, 0), Errno::NotDir)?);
    }
    let at = held.as_ref().unwrap_or(root).as_raw_fd();
    let access = match mode {
        Mode::Read => O_RDONLY,
        Mode::ReadWrite => O_RDWR,
        Mode::Create => O_RDWR | O_CREAT | O_EXCL,
    };
    let flags = access | O_NOFOLLOW | O_CLOEXEC;
    adopt(fd::openat(at, last, flags, 0o666), Errno::Inval)
}

/// Takes ownership of a descriptor `openat` just returned. `ELOOP`, which
/// `O_NOFOLLOW` raises on a symlink, becomes `on_loop`.
#[allow(unsafe_code)]
fn adopt(opened: Result<i32, rusty_libc::Errno>, on_loop: Errno) -> Result<File, Errno> {
    let raw = opened.map_err(|e| match e {
        rusty_libc::Errno::ELOOP => on_loop,
        other => host::errno(&io::Error::from_raw_os_error(other.code())),
    })?;
    // SAFETY: `raw` is a descriptor the kernel just returned, open and owned by
    // no one else, so the `File` takes sole ownership and closes it on drop.
    Ok(unsafe { File::from_raw_fd(raw) })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Read;
    use std::os::unix::fs::symlink;

    use super::*;

    /// A root with `dir/a.txt` and a decoy `outside/a.txt` beside it.
    fn tree(tag: &str) -> (std::path::PathBuf, File) {
        let base = std::env::temp_dir().join(format!("beneath-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("root/dir")).expect("tree");
        fs::create_dir(base.join("outside")).expect("outside");
        fs::write(base.join("root/dir/a.txt"), b"inside").expect("a");
        fs::write(base.join("outside/a.txt"), b"secret").expect("decoy");
        let root = open_root(&base.join("root")).expect("root");
        (base, root)
    }

    fn text(mut file: File) -> String {
        let mut out = String::new();
        file.read_to_string(&mut out).expect("read");
        out
    }

    #[test]
    fn reads_a_plain_file() {
        let (base, root) = tree("plain");
        let file = open(&root, Path::new("dir/a.txt"), Mode::Read).expect("open");
        assert_eq!(text(file), "inside");
        fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn an_ancestor_symlink_fails_closed() {
        let (base, root) = tree("ancestor");
        fs::remove_dir_all(base.join("root/dir")).expect("remove dir");
        symlink(base.join("outside"), base.join("root/dir")).expect("swap");
        let got = open(&root, Path::new("dir/a.txt"), Mode::Read);
        assert_eq!(got.err(), Some(Errno::NotDir));
        fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn a_final_symlink_fails_closed_for_every_mode() {
        let (base, root) = tree("final");
        symlink(base.join("outside/a.txt"), base.join("root/link")).expect("link");
        for mode in [Mode::Read, Mode::ReadWrite, Mode::Create] {
            let got = open(&root, Path::new("link"), mode);
            assert!(matches!(got.err(), Some(Errno::Inval | Errno::Exists)));
        }
        assert_eq!(
            fs::read(base.join("outside/a.txt")).expect("decoy"),
            b"secret"
        );
        fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn dot_dot_and_empty_paths_are_refused() {
        let (base, root) = tree("dots");
        for rel in ["../outside/a.txt", "dir/../dir/a.txt", "/etc/passwd", ""] {
            let got = open(&root, Path::new(rel), Mode::Read);
            assert_eq!(got.err(), Some(Errno::Inval), "{rel}");
        }
        fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn traversal_needs_search_permission_only() {
        use std::os::unix::fs::PermissionsExt;
        let (base, root) = tree("search");
        let dir = base.join("root/dir");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o111)).expect("chmod");
        let file = open(&root, Path::new("dir/a.txt"), Mode::Read);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).expect("restore");
        assert_eq!(text(file.expect("open")), "inside");
        fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn a_root_moved_or_replaced_is_stale() {
        let (base, root) = tree("root");
        let path = base.join("root");
        check_root(&root, &path).expect("same root");
        fs::rename(&path, base.join("old-root")).expect("move root");
        assert_eq!(check_root(&root, &path).err(), Some(Errno::NoEnt));
        fs::create_dir(&path).expect("replacement");
        assert_eq!(check_root(&root, &path).err(), Some(Errno::Stale));
        fs::remove_dir_all(base).expect("cleanup");
    }

    #[test]
    fn an_ancestor_moved_out_before_the_open_is_not_found() {
        let (base, root) = tree("reparent");
        fs::rename(base.join("root/dir"), base.join("outside/dir")).expect("reparent");
        let got = open(&root, Path::new("dir/a.txt"), Mode::Read);
        assert_eq!(got.err(), Some(Errno::NoEnt));
        fs::remove_dir_all(base).expect("cleanup");
    }

    /// A writer flips `dir` between a real directory and a symlink to the
    /// outside while we open through it: every open either reads the inside
    /// file or fails; none ever reaches the decoy.
    #[test]
    fn racing_a_symlink_swap_never_escapes() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (base, root) = tree("race");
        let stop = AtomicBool::new(true);
        let (real, away, out) = (
            base.join("root/dir"),
            base.join("root/dir.away"),
            base.join("outside"),
        );
        fs::rename(&real, &away).expect("park real dir");
        let flipper = std::thread::scope(|scope| {
            let handle = scope.spawn(|| {
                let mut swaps = 0u32;
                while stop.load(Ordering::Relaxed) {
                    let _ = symlink(&out, &real);
                    let _ = fs::remove_file(&real);
                    let _ = fs::rename(&away, &real);
                    let _ = fs::rename(&real, &away);
                    swaps += 1;
                }
                swaps
            });
            for _ in 0..20_000 {
                if let Ok(file) = open(&root, Path::new("dir/a.txt"), Mode::Read) {
                    assert_ne!(text(file), "secret", "escaped the root");
                }
            }
            stop.store(false, Ordering::Relaxed);
            handle.join().expect("flipper")
        });
        assert!(flipper > 0, "the flipper never ran");
        fs::remove_dir_all(base).expect("cleanup");
    }
}
