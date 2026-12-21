//! The C ABI the page calls. Every `*mut Host` comes from [`brd_new`] and every
//! buffer from [`brd_alloc`]; the page owns their lifetimes. Strings cross as
//! UTF-8 bytes in module memory.
#![allow(unsafe_code)]

use crate::{Host, Key};

/// Reserve `len` bytes in module memory for the page to write into.
#[unsafe(no_mangle)]
pub extern "C" fn brd_alloc(len: usize) -> *mut u8 {
    let mut v = vec![0u8; len].into_boxed_slice();
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Release a buffer from [`brd_alloc`] with the same `len`.
///
/// # Safety
/// `ptr` and `len` must be exactly what `brd_alloc` returned and was given.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) });
    }
}

/// A new host drawing with the interface font's regular and medium faces (the
/// TrueType files, each `len` bytes at its pointer; copied, so the page may
/// free them after), or null if either does not parse.
///
/// # Safety
/// Each pointer is valid for its length, or the length is 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_new(
    regular: *const u8,
    regular_len: usize,
    medium: *const u8,
    medium_len: usize,
) -> *mut Host {
    let bytes = |p: *const u8, n: usize| -> &[u8] {
        if p.is_null() || n == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(p, n) }
        }
    };
    Host::new(bytes(regular, regular_len), bytes(medium, medium_len))
        .map_or(std::ptr::null_mut(), |h| Box::into_raw(Box::new(h)))
}

/// Drop a host.
///
/// # Safety
/// `host` must come from `brd_new` and not be used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_drop(host: *mut Host) {
    if !host.is_null() {
        drop(unsafe { Box::from_raw(host) });
    }
}

/// The canvas is `w` by `h` px at `scale_milli`/1000 device pixels per px.
///
/// # Safety
/// `host` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_resize(host: *mut Host, w: u32, h: u32, scale_milli: u32) {
    if let Some(host) = unsafe { host.as_mut() } {
        host.resize(w as f32, h as f32, scale_milli as f32 / 1000.0);
    }
}

/// Read everything afresh.
///
/// # Safety
/// `host` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_start(host: *mut Host) {
    if let Some(host) = unsafe { host.as_mut() } {
        host.start();
    }
}

/// Check what changed on the board; call on a timer.
///
/// # Safety
/// `host` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_poll(host: *mut Host) {
    if let Some(host) = unsafe { host.as_mut() } {
        host.poll();
    }
}

/// A key, by number: 1 up, 2 down, 3 left, 4 right, 5 refresh, 6 cycle
/// project, 7 enter. Returns 0, or -1 for a number it does not know.
///
/// # Safety
/// `host` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_key(host: *mut Host, code: u32) -> i32 {
    let (Some(host), Some(key)) = (unsafe { host.as_mut() }, Key::from_code(code)) else {
        return -1;
    };
    host.key(key);
    0
}

/// The answer to read `seq`: `ok` 1 with the response body, or 0 with the
/// reason it failed. Returns 0, or -1 for text that is not UTF-8.
///
/// # Safety
/// `host` is live; `ptr` points at `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_reply(
    host: *mut Host,
    seq: u32,
    ok: i32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let Some(host) = (unsafe { host.as_mut() }) else {
        return -1;
    };
    let bytes = if ptr.is_null() {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(ptr, len) }
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return -1;
    };
    host.reply(seq, if ok == 1 { Ok(text) } else { Err(text) });
    0
}

/// What the host last [`brd_ask`]ed for, kept for the page to read.
#[derive(Default)]
pub struct Pending {
    op: String,
    args: String,
}

thread_local! {
    static PENDING: std::cell::RefCell<Pending> = std::cell::RefCell::new(Pending::default());
}

/// Take the read the host wants made: its number (0 for none). The page then
/// reads the operation with [`brd_ask_op`] and the JSON body, if any, with
/// [`brd_ask_args`], and answers with [`brd_reply`].
///
/// # Safety
/// `host` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_ask(host: *mut Host) -> u32 {
    let Some(ask) = (unsafe { host.as_mut() }).and_then(Host::take_ask) else {
        return 0;
    };
    PENDING.with(|p| {
        *p.borrow_mut() = Pending {
            op: ask.op.to_owned(),
            args: ask.args.unwrap_or_default(),
        };
    });
    ask.seq
}

/// The operation of the last [`brd_ask`]: a pointer, its length at `len`.
///
/// # Safety
/// `len` is writable. The bytes are valid until the next `brd_ask`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_ask_op(len: *mut usize) -> *const u8 {
    PENDING.with(|p| {
        let p = p.borrow();
        if let Some(len) = unsafe { len.as_mut() } {
            *len = p.op.len();
        }
        p.op.as_ptr()
    })
}

/// The JSON arguments of the last [`brd_ask`]: a pointer, its length at `len`
/// (0: none).
///
/// # Safety
/// `len` is writable. The bytes are valid until the next `brd_ask`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_ask_args(len: *mut usize) -> *const u8 {
    PENDING.with(|p| {
        let p = p.borrow();
        if let Some(len) = unsafe { len.as_mut() } {
            *len = p.args.len();
        }
        p.args.as_ptr()
    })
}

/// What is on screen as JSON text, for the page's hidden DOM mirror (card
/// #1835): a pointer, its length at `len`. Valid until the next call.
///
/// # Safety
/// `host` is live; `len` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_mirror(host: *mut Host, len: *mut usize) -> *const u8 {
    let Some(host) = (unsafe { host.as_ref() }) else {
        return std::ptr::null();
    };
    MIRROR.with(|m| {
        *m.borrow_mut() = host.mirror();
        let m = m.borrow();
        if let Some(len) = unsafe { len.as_mut() } {
            *len = m.len();
        }
        m.as_ptr()
    })
}

thread_local! {
    static MIRROR: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Repaint if anything changed: 1 when the picture is new, else 0. Then read
/// it with [`brd_frame_ptr`] (RGBA, `w * h * 4` bytes) and [`brd_frame_size`].
///
/// # Safety
/// `host` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_frame(host: *mut Host) -> i32 {
    match unsafe { host.as_mut() } {
        Some(host) => i32::from(host.frame().1),
        None => -1,
    }
}

/// The picture's RGBA bytes, valid until the next `brd_frame`.
///
/// # Safety
/// `host` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_frame_ptr(host: *mut Host) -> *const u8 {
    match unsafe { host.as_mut() } {
        Some(host) => host.frame().0.rgba.as_ptr(),
        None => std::ptr::null(),
    }
}

/// The picture's size: width in the high 16 bits, height in the low 16.
///
/// # Safety
/// `host` is live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn brd_frame_size(host: *mut Host) -> u32 {
    match unsafe { host.as_mut() } {
        Some(host) => {
            let f = host.frame().0;
            (f.width.min(0xffff) as u32) << 16 | f.height.min(0xffff) as u32
        }
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_abi_asks_replies_and_paints() {
        let host = unsafe {
            brd_new(
                crate::host::tests::REGULAR.as_ptr(),
                crate::host::tests::REGULAR.len(),
                crate::host::tests::MEDIUM.as_ptr(),
                crate::host::tests::MEDIUM.len(),
            )
        };
        assert!(!host.is_null());
        assert!(
            unsafe { brd_new(std::ptr::null(), 0, std::ptr::null(), 0) }.is_null(),
            "no fonts, no host"
        );
        unsafe {
            brd_resize(host, 200, 120, 1000);
            brd_start(host);
            let seq = brd_ask(host);
            assert_eq!(seq, 1);
            let mut len = 0usize;
            let op = std::slice::from_raw_parts(brd_ask_op(&mut len), len);
            assert_eq!(op, b"board_projects");
            brd_ask_args(&mut len);
            assert_eq!(len, 0, "no arguments");
            let body = br#"{"projects":{"wheelhouse":{}}}"#;
            assert_eq!(brd_reply(host, seq, 1, body.as_ptr(), body.len()), 0);
            assert_eq!(brd_ask(host), 2, "the next read");
            assert_eq!(brd_reply(host, 2, 1, [0xff].as_ptr(), 1), -1, "not UTF-8");
            assert_eq!(brd_frame(host), 1);
            assert_eq!(brd_frame(host), 0);
            assert_eq!(brd_frame_size(host), 200 << 16 | 120);
            assert!(!brd_frame_ptr(host).is_null());
            let mut n = 0usize;
            let p = brd_mirror(host, &mut n);
            let mirror = std::str::from_utf8(std::slice::from_raw_parts(p, n)).unwrap();
            assert!(mirror.contains("\"status\":\"loading\""), "{mirror}");
            assert_eq!(brd_key(host, 99), -1);
            assert_eq!(brd_key(host, 2), 0);
            brd_drop(host);
        }
    }
}
