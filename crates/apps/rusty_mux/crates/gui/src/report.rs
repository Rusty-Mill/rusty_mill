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

/// Whether the program has neither a stderr it was handed (a console, a file
/// or a pipe, so a script or test never blocks on a box) nor a parent
/// console to attach to. The attach leaves handed handles as they are.
#[cfg(windows)]
fn no_terminal() -> bool {
    use std::os::windows::io::AsRawHandle;

    let handle = std::io::stderr().as_raw_handle();
    // Null: none. -1: `INVALID_HANDLE_VALUE`.
    let handed = !handle.is_null() && handle as isize != -1;
    // Fails when there is no parent console, or this program already has
    // one (a debug build).
    let attached = rusty_win32::console::attach(None).is_ok();
    !handed && !attached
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
