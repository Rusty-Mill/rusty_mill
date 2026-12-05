//! Where `rusty-mux-gui`'s messages go (D444-D446). A release build on
//! Windows is a GUI program with no console of its own, so it borrows the
//! launching terminal's. Started with no terminal at all (a shortcut,
//! Explorer), only a fatal error is shown, in a message box.

/// Whether a fatal error needs a message box, once [`Report::start`] has
/// run.
#[derive(Clone, Copy)]
pub struct Report {
    dialog: bool,
}

impl Report {
    /// Call before the first message. Attaches to the parent's console on
    /// Windows, and shows a panic of the main thread as any fatal error.
    pub fn start() -> Report {
        let report = Report {
            dialog: no_terminal(),
        };
        if report.dialog {
            let printed = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                printed(info);
                if std::thread::current().name() == Some("main") {
                    message_box(&info.to_string());
                }
            }));
        }
        report
    }

    /// Prints `message`, which ends the program, and shows it in a box when
    /// nothing would print it.
    pub fn fatal(self, message: &str) {
        eprintln!("rusty-mux-gui: {message}");
        if self.dialog {
            message_box(message);
        }
    }
}

/// Attaches to the parent's console, keeping any stdout or stderr the program
/// was handed (D446). Returns whether it has neither of those (a console, a
/// file or a pipe, so a script or test never blocks on a box) nor a parent
/// console to attach to.
#[cfg(windows)]
fn no_terminal() -> bool {
    use rusty_win32::handle::{STD_ERROR_HANDLE, STD_OUTPUT_HANDLE, get_std_handle};

    // `None` or an error: the launcher handed none.
    let [out, err] = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
        .map(|slot| (slot, get_std_handle(slot).ok().flatten()));
    // Fails when there is no parent console, or this program already has
    // one (a debug build).
    let attached = rusty_win32::console::attach(None).is_ok();
    // A launcher that sets no `STARTF_USESTDHANDLES`, as `cmd.exe` does not
    // even when redirecting, has its handles replaced by the attach.
    if attached {
        for (slot, handle) in [out, err] {
            let Some(handle) = handle else { continue };
            // SAFETY: the handle this process was started with, which the
            // attach unslots but does not close, and nothing else closes.
            if let Err(e) = unsafe { rusty_win32::handle::set_std_handle(slot, handle) } {
                eprintln!("rusty-mux-gui: redirected output is lost: {e}");
            }
        }
    }
    wants_dialog(err.1.is_some(), out.1.is_some(), attached)
}

/// A box only for a launch nobody automates: Explorer or a shortcut hands
/// no stdio. A piped stdout with stderr unset is a script (D448).
#[cfg(any(windows, test))]
fn wants_dialog(stderr_handed: bool, stdout_handed: bool, attached: bool) -> bool {
    !(stderr_handed || stdout_handed || attached)
}

#[cfg(not(windows))]
fn no_terminal() -> bool {
    false
}

#[cfg(windows)]
fn message_box(message: &str) {
    const MB_ICONERROR: u32 = 0x10;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(
            window: *mut core::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }

    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, caption) = (wide(message), wide("rusty-mux-gui"));
    // SAFETY: both strings are NUL-terminated UTF-16 that outlives the
    // call, and a null owner window is allowed.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_ICONERROR,
        );
    }
}

#[cfg(not(windows))]
fn message_box(_message: &str) {}

#[cfg(test)]
mod tests {
    use super::wants_dialog;

    #[test]
    fn only_a_launch_with_no_stdio_and_no_console_gets_a_box() {
        assert!(wants_dialog(false, false, false));
        assert!(!wants_dialog(true, false, false), "stderr handed");
        assert!(
            !wants_dialog(false, true, false),
            "stdout piped, stderr unset"
        );
        assert!(!wants_dialog(false, false, true), "parent console");
    }
}
