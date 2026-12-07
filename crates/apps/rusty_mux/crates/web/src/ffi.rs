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

/// Feed `len` bytes at `data`. Returns 0, or -1 on a protocol error (the view
/// is then dead; read the text with [`mux_error`]).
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
        Ok(()) => 0,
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
