//! Dialing a server's socket with a deadline and a cancel check, and saying
//! plainly why a dial failed. Shared by `rusty-mux-ctl` and the GUI's host
//! hub (C58).

use std::io;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(any(unix, windows))]
use std::path::Path;

#[cfg(windows)]
use platform_windows::WindowsUnixStream as UnixStream;

#[cfg(any(unix, windows))]
use crate::stop::POLL;
use crate::stop::Stop;

/// A stream to the server at `path`. When `stop` is bounded, connecting
/// gives up with it too (on Linux; elsewhere only once connected), and the
/// stream times out every [`POLL`] so [`Conn`] notices a stop. On Windows
/// a timed-out send leaves the connection unusable, so writes time out
/// once, at the deadline (see [`write_timeout`]); a stop with no deadline
/// leaves them unbounded.
#[cfg(any(unix, windows))]
pub fn connect(path: &Path, stop: &Stop) -> io::Result<UnixStream> {
    rusty_mux_proto::endpoint::check_socket_path(path).map_err(io::Error::other)?;
    if !stop.is_bounded() {
        return connect_blocking(path);
    }
    let stream = connect_bounded(path, stop)?;
    stream.set_read_timeout(Some(POLL))?;
    #[cfg(unix)]
    stream.set_write_timeout(Some(POLL))?;
    #[cfg(windows)]
    stream.set_write_timeout(write_timeout(stop))?;
    Ok(stream)
}

/// The Windows write timeout for `stop`: the time left to its deadline,
/// at least 1 ms (Winsock reads 0 as "never"), or none without a deadline.
#[cfg_attr(not(windows), allow(dead_code))]
fn write_timeout(stop: &Stop) -> Option<std::time::Duration> {
    stop.left()
        .map(|left| left.max(std::time::Duration::from_millis(1)))
}

#[cfg(unix)]
fn connect_blocking(path: &Path) -> io::Result<UnixStream> {
    UnixStream::connect(path)
}

/// Never `InvalidData`, which would read as a protocol failure (exit 1)
/// instead of an unreachable server (exit 4).
#[cfg(windows)]
fn connect_blocking(path: &Path) -> io::Result<UnixStream> {
    UnixStream::connect(path).map_err(|e| io::Error::other(format!("{e:?}")))
}

/// Connects without blocking, retrying while the server's accept backlog
/// is full, which `std`'s connect would wait out for ever.
#[cfg(target_os = "linux")]
fn connect_bounded(path: &Path, stop: &Stop) -> io::Result<UnixStream> {
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;

    use rusty_libc::Errno;
    use rusty_libc::socket::{
        AF_UNIX, SOCK_CLOEXEC, SOCK_NONBLOCK, SOCK_STREAM, SockAddrUn, connect_un, socket,
    };

    stop.check()?;
    let addr = SockAddrUn::new(path.as_os_str().as_bytes()).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "socket path too long or empty")
    })?;
    let fd = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC | SOCK_NONBLOCK, 0)?;
    // SAFETY: `fd` is a socket just opened here and owned by nothing else.
    let stream = UnixStream::from(unsafe { OwnedFd::from_raw_fd(fd) });
    loop {
        match connect_un(fd, &addr) {
            Ok(()) => break,
            Err(Errno::EAGAIN | Errno::EINTR) => {
                stop.check()?;
                std::thread::sleep(POLL);
            }
            Err(errno) => return Err(errno.into()),
        }
    }
    stream.set_nonblocking(false)?;
    Ok(stream)
}

#[cfg(any(windows, all(unix, not(target_os = "linux"))))]
fn connect_bounded(path: &Path, stop: &Stop) -> io::Result<UnixStream> {
    stop.check()?;
    connect_blocking(path)
}

/// Why `socket` could not be reached: plainly "no server" when nothing is
/// there at all (the raw error says little, and on Windows it is
/// `WSAENETDOWN`), else the error.
pub fn unreachable(socket: &Path, e: &io::Error) -> String {
    // A path too long to connect to says so, whether or not it exists.
    if let Err(reason) = rusty_mux_proto::endpoint::check_socket_path(socket) {
        return reason;
    }
    let lookup = std::fs::symlink_metadata(socket).err().map(|e| e.kind());
    describe(socket, e, lookup)
}

/// [`unreachable`]'s message, given how looking `socket` up failed: only
/// a lookup that found nothing says no server is running; any other
/// failure (no permission, a loop) keeps the connect error.
pub fn describe(socket: &Path, e: &io::Error, lookup: Option<io::ErrorKind>) -> String {
    let shown = socket.display();
    match lookup {
        Some(io::ErrorKind::NotFound) => format!("no server is running: nothing at {shown}"),
        _ => format!("{shown}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_write_timeout_needs_a_deadline() {
        assert_eq!(write_timeout(&Stop::default().or_when(|| false)), None);
        let left = write_timeout(&Stop::after(Duration::from_secs(5))).expect("a deadline");
        assert!(left > Duration::from_secs(4) && left <= Duration::from_secs(5));
    }

    #[test]
    fn a_passed_deadline_still_times_out() {
        // 0 would be Winsock's "never", and std refuses it.
        assert_eq!(
            write_timeout(&Stop::after(Duration::ZERO)),
            Some(Duration::from_millis(1))
        );
    }
    #[test]
    fn only_a_missing_socket_reads_as_no_server() {
        let socket = Path::new("/run/x/default.sock");
        let refused = io::Error::from(io::ErrorKind::ConnectionRefused);
        let missing = describe(socket, &refused, Some(io::ErrorKind::NotFound));
        assert_eq!(
            missing,
            "no server is running: nothing at /run/x/default.sock"
        );
        for lookup in [Some(io::ErrorKind::PermissionDenied), None] {
            let said = describe(socket, &refused, lookup);
            assert!(
                said.starts_with("/run/x/default.sock: "),
                "{lookup:?}: {said}"
            );
        }
    }
}
