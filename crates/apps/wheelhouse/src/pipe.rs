//! Child-process plumbing shared by the GUI's subprocess runners (the board
//! client in `lel::feed`, the portfolio CLI): a deadline-bounded readiness
//! check for a child's output pipe, and the Windows no-console flag.

use std::io::Read;
use std::process::Command;
#[cfg(windows)]
use std::time::Duration;
use std::time::Instant;

/// How often a pipe reader looks again while its pipe has nothing to read.
#[cfg(windows)]
const PIPE_POLL: Duration = Duration::from_millis(20);

/// A child's output pipe that can be checked for data without blocking.
#[cfg(unix)]
pub(crate) trait Pipe: Read + std::os::fd::AsRawFd + Send + 'static {}
#[cfg(unix)]
impl<T: Read + std::os::fd::AsRawFd + Send + 'static> Pipe for T {}
#[cfg(windows)]
pub(crate) trait Pipe: Read + std::os::windows::io::AsRawHandle + Send + 'static {}
#[cfg(windows)]
impl<T: Read + std::os::windows::io::AsRawHandle + Send + 'static> Pipe for T {}

/// Waits until `pipe` has data or is closed (a read then returns at once);
/// `false` once `last` passes first.
#[cfg(unix)]
pub(crate) fn readable(pipe: &impl Pipe, last: Instant) -> bool {
    loop {
        let left = last.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        let mut fd = libc::pollfd {
            fd: pipe.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let ms = libc::c_int::try_from(left.as_millis().max(1)).unwrap_or(libc::c_int::MAX);
        // SAFETY: one valid pollfd on a descriptor `pipe` owns for this call.
        let n = unsafe { libc::poll(&mut fd, 1, ms) };
        // Data, hang-up or an error: the read that follows answers which.
        if n > 0
            || (n < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted)
        {
            return true;
        }
    }
}

/// Waits until `pipe` has data or is closed (a read then returns at once);
/// `false` once `last` passes first. Anonymous pipes can't be waited on, so
/// this asks `PeekNamedPipe` every [`PIPE_POLL`].
#[cfg(windows)]
pub(crate) fn readable(pipe: &impl Pipe, last: Instant) -> bool {
    loop {
        // The deadline first, so a pipe that never runs dry still stops.
        if Instant::now() >= last {
            return false;
        }
        // SAFETY: the handle is the open read end of the child's pipe, owned
        // by `pipe` for the whole call.
        match unsafe { rusty_win32::handle::pipe_bytes_available(pipe.as_raw_handle()) } {
            // Data, or a broken pipe (the writers are gone): read it.
            Ok(n) if n > 0 => return true,
            Err(_) => return true,
            Ok(_) => {}
        }
        std::thread::sleep(PIPE_POLL);
    }
}

/// No console window flashes up for the child of a GUI program on Windows.
#[cfg(windows)]
pub(crate) fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub(crate) fn hide_console(_: &mut Command) {}
