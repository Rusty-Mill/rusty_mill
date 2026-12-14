//! The C ABI the page calls. Every pointer is a `*mut View` from [`mux_new`]
//! or a buffer from [`mux_alloc`]; the page owns their lifetimes.
#![allow(unsafe_code)]

use crate::{CELL_WORDS, View};

/// Reserve `len` bytes in module memory for the page to write into.
#[unsafe(no_mangle)]
pub extern "C" fn mux_alloc(len: usize) -> *mut u8 {
    let mut v = vec![0u8; len].into_boxed_slice();
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Release a buffer from [`mux_alloc`] with the same `len`.
///
/// # Safety
/// `ptr` and `len` must be exactly what `mux_alloc` returned and was given.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) });
    }
}

/// A new, empty view.
#[unsafe(no_mangle)]
pub extern "C" fn mux_new() -> *mut View {
    Box::into_raw(Box::default())
}

/// Drop a view.
///
/// # Safety
/// `view` must come from `mux_new` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_drop(view: *mut View) {
    if !view.is_null() {
        drop(unsafe { Box::from_raw(view) });
    }
}

/// Begin the attach to the block whose 16 uuid bytes are at `block`. Returns
/// 0 or -1. Then send what [`mux_out`] holds, after the 32 token bytes.
///
/// # Safety
/// `view` is live; `block` points at 16 readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_start(view: *mut View, block: *const u8) -> i32 {
    let (Some(view), Some(block)) = (unsafe { view.as_mut() }, unsafe { block.as_ref() }) else {
        return -1;
    };
    let Ok(bytes) = <[u8; 16]>::try_from(unsafe { std::slice::from_raw_parts(block, 16) }) else {
        return -1;
    };
    match view.start(bytes) {
        Ok(()) => 0,
        Err(e) => {
            view.set_last_error(e);
            -1
        }
    }
}

/// Like [`mux_start`], continuing the client whose 16 id bytes are at
/// `client` and 16 token bytes at `token` (from [`mux_takeover`] of the
/// connection that dropped). Returns 0 or -1.
///
/// # Safety
/// `view` is live; `block`, `client` and `token` each point at 16 readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_resume(
    view: *mut View,
    block: *const u8,
    client: *const u8,
    token: *const u8,
) -> i32 {
    let Some(view) = (unsafe { view.as_mut() }) else {
        return -1;
    };
    let read = |p: *const u8| {
        (!p.is_null())
            .then(|| <[u8; 16]>::try_from(unsafe { std::slice::from_raw_parts(p, 16) }).ok())
            .flatten()
    };
    let (Some(block), Some(client), Some(token)) = (read(block), read(client), read(token)) else {
        return -1;
    };
    match view.start_with(block, Some((client, token))) {
        Ok(()) => 0,
        Err(e) => {
            view.set_last_error(e);
            -1
        }
    }
}

/// Write the connection's 16 client id bytes at `client` and the 16 token
/// bytes for the next [`mux_resume`] at `token`. Returns 0, or -1 when the
/// `Welcome` gave none.
///
/// # Safety
/// `view` is live; `client` and `token` each point at 16 writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_takeover(view: *const View, client: *mut u8, token: *mut u8) -> i32 {
    let Some((c, t)) = unsafe { view.as_ref() }.and_then(View::takeover) else {
        return -1;
    };
    unsafe {
        std::ptr::copy_nonoverlapping(c.as_ptr(), client, 16);
        std::ptr::copy_nonoverlapping(t.as_ptr(), token, 16);
    }
    0
}

/// 1 once the `Welcome` continued the client given to [`mux_resume`].
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_resumed(view: *const View) -> i32 {
    unsafe { view.as_ref() }.is_some_and(|v| v.resumed()).into()
}

/// The bytes to send now; length from [`mux_out_len`]. Call [`mux_sent`]
/// once they are sent.
///
/// # Safety
/// `view` is live. The pointer is valid until the next call on the view.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_out(view: *const View) -> *const u8 {
    unsafe { view.as_ref() }.map_or(std::ptr::null(), |v| v.outgoing().as_ptr())
}

/// Length of the bytes at [`mux_out`].
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_out_len(view: *const View) -> usize {
    unsafe { view.as_ref() }.map_or(0, |v| v.outgoing().len())
}

/// The bytes at [`mux_out`] have been sent.
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_sent(view: *mut View) {
    if let Some(v) = unsafe { view.as_mut() } {
        v.sent();
    }
}

/// Send the `Attach` again, after a refusal. Returns 0 or -1.
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_attach(view: *mut View) -> i32 {
    let Some(view) = (unsafe { view.as_mut() }) else {
        return -1;
    };
    match view.attach() {
        Ok(()) => 0,
        Err(e) => {
            view.set_last_error(e);
            -1
        }
    }
}

/// Write the connection's 16 client id bytes at `out`. Returns 0, or -1
/// before the `Welcome`.
///
/// # Safety
/// `view` is live; `out` points at 16 writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_client(view: *const View, out: *mut u8) -> i32 {
    let Some(id) = unsafe { view.as_ref() }.and_then(View::client) else {
        return -1;
    };
    unsafe { std::ptr::copy_nonoverlapping(id.as_ptr(), out, 16) };
    0
}

/// Type `len` bytes at `data` into the block (asks for the lease first when
/// the connection has none). Returns 0, or -1 if refused locally (text in
/// [`mux_error`]); a server refusal comes back from [`mux_push`] as 2.
///
/// # Safety
/// `view` is live; `data` points at `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_input(view: *mut View, data: *const u8, len: usize) -> i32 {
    let (Some(view), true) = (unsafe { view.as_mut() }, !data.is_null()) else {
        return -1;
    };
    match view.input(unsafe { std::slice::from_raw_parts(data, len) }) {
        Ok(()) => 0,
        Err(e) => {
            view.set_last_error(e);
            -1
        }
    }
}

/// Paste `len` bytes at `data`: like [`mux_input`], wrapped in the paste
/// markers when the program turned on bracketed paste.
///
/// # Safety
/// `view` is live; `data` points at `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_paste(view: *mut View, data: *const u8, len: usize) -> i32 {
    let (Some(view), true) = (unsafe { view.as_mut() }, !data.is_null()) else {
        return -1;
    };
    match view.paste(unsafe { std::slice::from_raw_parts(data, len) }) {
        Ok(()) => 0,
        Err(e) => {
            view.set_last_error(e);
            -1
        }
    }
}

/// Ask for the block to be `cols` x `rows`. Returns 1 if a `Resize` was
/// queued, 0 if not (no screen, no lease, or no change), -1 on a bad size
/// (text in [`mux_error`]). Resizing never asks for the lease.
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_resize(view: *mut View, cols: u32, rows: u32) -> i32 {
    let Some(view) = (unsafe { view.as_mut() }) else {
        return -1;
    };
    let (Ok(cols), Ok(rows)) = (u16::try_from(cols), u16::try_from(rows)) else {
        view.set_last_error("size out of range".into());
        return -1;
    };
    match view.resize(cols, rows) {
        Ok(sent) => sent.into(),
        Err(e) => {
            view.set_last_error(e);
            -1
        }
    }
}

/// Report a mouse event at cell (`col`, `row`): `action` 0 press, 1 release,
/// 2 move; `button` 0 left, 1 middle, 2 right, 3 none, 4 wheel up, 5 wheel
/// down; `mods` bit 0 shift, 1 alt, 2 ctrl. Returns 1 if bytes were typed or
/// queued (the lease is asked for as for [`mux_input`], except for motion),
/// 0 if the program wants no such report, -1 on a bad argument or a local
/// refusal (text in [`mux_error`]).
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_mouse(
    view: *mut View,
    action: u32,
    button: u32,
    mods: u32,
    col: u32,
    row: u32,
) -> i32 {
    use crate::{Action, Button};
    let Some(view) = (unsafe { view.as_mut() }) else {
        return -1;
    };
    let action = match action {
        0 => Action::Press,
        1 => Action::Release,
        2 => Action::Move,
        _ => return -1,
    };
    let button = match button {
        0 => Button::Left,
        1 => Button::Middle,
        2 => Button::Right,
        3 => Button::Hover,
        4 => Button::WheelUp,
        5 => Button::WheelDown,
        _ => return -1,
    };
    let (Ok(col), Ok(row)) = (u16::try_from(col), u16::try_from(row)) else {
        return -1;
    };
    match view.mouse(action, button, (mods & 7) as u8, col, row) {
        Ok(sent) => sent.into(),
        Err(e) => {
            view.set_last_error(e);
            -1
        }
    }
}

/// Scroll the view `lines` into history (negative: toward the live
/// screen). Returns 1 if it moved, else 0. Local to this client.
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_scroll(view: *mut View, lines: i32) -> i32 {
    unsafe { view.as_mut() }
        .is_some_and(|v| v.scroll(lines))
        .into()
}

/// How many lines the view is scrolled up (0 at the live screen).
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_scrolled(view: *const View) -> u32 {
    unsafe { view.as_ref() }.map_or(0, |v| v.scrolled().0 as u32)
}

/// How many lines of history the view has.
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_history(view: *const View) -> u32 {
    unsafe { view.as_ref() }.map_or(0, |v| v.scrolled().1 as u32)
}

/// The size the server accepts that best fits `cols` x `rows`, packed as
/// `cols << 16 | rows`: within its per-axis, screen and retained-cell limits.
#[unsafe(no_mangle)]
pub extern "C" fn mux_fit(cols: u32, rows: u32) -> u32 {
    let clamp = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
    let (cols, rows) = View::fit(clamp(cols), clamp(rows));
    u32::from(cols) << 16 | u32::from(rows)
}

/// The program's terminal modes, see [`crate::Modes::bits`].
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_modes(view: *const View) -> u32 {
    unsafe { view.as_ref() }.map_or(0, |v| v.modes().bits())
}

/// The input lease: 0 none, 1 being asked for, 2 held.
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_lease(view: *const View) -> i32 {
    match unsafe { view.as_ref() }.map(View::lease) {
        Some(crate::Lease::Asking(_)) => 1,
        Some(crate::Lease::Held) => 2,
        _ => 0,
    }
}

/// Feed `len` bytes at `data`. Returns 0; 1 if the server refused the
/// `Attach` (reason in [`mux_error`]; fix the cause, then [`mux_attach`]); 2 if
/// it refused typing, or 3 if it refused a resize (reason in [`mux_error`]); or
/// -1 on a protocol error (the view is then dead; text in [`mux_error`]).
///
/// # Safety
/// `view` is live; `data` points at `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_push(view: *mut View, data: *const u8, len: usize) -> i32 {
    let (Some(view), true) = (unsafe { view.as_mut() }, !data.is_null()) else {
        return -1;
    };
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    match view.push(bytes) {
        Ok(()) => match view.refusal().map(str::to_owned) {
            Some(reason) => {
                view.set_last_error(reason);
                1
            }
            None => match view.typing_refusal().map(str::to_owned) {
                Some(reason) => {
                    view.set_last_error(reason);
                    2
                }
                None => match view.take_resize_refusal() {
                    Some(reason) => {
                        view.set_last_error(reason);
                        3
                    }
                    None => 0,
                },
            },
        },
        Err(e) => {
            view.set_last_error(e);
            -1
        }
    }
}

/// The last error as UTF-8: pointer here, length from [`mux_error_len`].
///
/// # Safety
/// `view` is live. The pointer is valid until the next call on the view.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_error(view: *const View) -> *const u8 {
    unsafe { view.as_ref() }.map_or(std::ptr::null(), |v| v.last_error().as_ptr())
}

/// Length of the text at [`mux_error`].
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_error_len(view: *const View) -> usize {
    unsafe { view.as_ref() }.map_or(0, |v| v.last_error().len())
}

/// 1 once the screen is there, else 0.
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_ready(view: *const View) -> i32 {
    unsafe { view.as_ref() }.is_some_and(|v| v.ready()).into()
}

/// Screen size packed as `cols << 16 | rows` (both at most 4096), 0 if none.
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_size(view: *const View) -> u32 {
    let (cols, rows) = unsafe { view.as_ref() }.map_or((0, 0), View::size);
    (cols as u32) << 16 | rows as u32
}

/// Cursor packed as `visible << 31 | col << 16 | row`; 0 if none.
///
/// # Safety
/// `view` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_cursor(view: *const View) -> u32 {
    let Some(c) = unsafe { view.as_ref() }.and_then(View::cursor) else {
        return 0;
    };
    u32::from(c.visible) << 31 | (c.col as u32) << 16 | c.row as u32
}

/// Rebuild the cell buffer and return its address; it holds
/// `cols * rows * 4` words, see [`CELL_WORDS`]. Null if there is no screen.
///
/// # Safety
/// `view` is live. The buffer is valid until the next call on the view.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mux_cells(view: *mut View) -> *const u32 {
    match unsafe { view.as_mut() }.map(View::cells) {
        Some(c) if !c.is_empty() => c.as_ptr(),
        _ => std::ptr::null(),
    }
}

/// Words per cell, for the page to stride by.
#[unsafe(no_mangle)]
pub extern "C" fn mux_cell_words() -> usize {
    CELL_WORDS
}

/// Set the engine's clock to `ms` milliseconds on the page's clock (pass
/// `performance.now()` before pushing bytes). wasm32 has no clock of its own
/// (`rusty_term_core::time`); on other targets this does nothing.
#[unsafe(no_mangle)]
pub extern "C" fn mux_now(ms: f64) {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    rusty_term_core::time::set_now((ms.max(0.0) * 1e6) as u64);
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    let _ = ms;
}
