//! `LoadLibraryW`/`GetProcAddress`/`FreeLibrary` — dynamic module loading,
//! the primitive a caller needs to reach a DLL that isn't linked at build
//! time (e.g. a hardware vendor's driver-supplied loader such as
//! `vulkan-1.dll`, resolved at runtime rather than via a static `#[link]`
//! import). [`handle`] already resolves symbols out of a module the
//! process has *already* loaded (`kernel32.dll`, via `GetModuleHandleW`);
//! this module is the counterpart for a module that first has to be
//! loaded.

use crate::error::Win32Error;
use crate::handle::RawHandle;
use crate::wide::to_wide;

extern crate alloc;
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(file_name: *const u16) -> RawHandle;
    fn LoadLibraryExW(file_name: *const u16, file: RawHandle, flags: u32) -> RawHandle;
    fn GetProcAddress(module: RawHandle, proc_name: *const u8) -> *mut core::ffi::c_void;
    fn FreeLibrary(module: RawHandle) -> i32;
}

/// Loads `name` (e.g. `"vulkan-1.dll"`) via `LoadLibraryW`, searching the
/// standard DLL search order.
pub fn load_library(name: &str) -> Result<RawHandle, Win32Error> {
    let wide = to_wide(name)?;
    // SAFETY: `wide` is a valid null-terminated UTF-16 string for the
    // duration of this call.
    let handle = unsafe { LoadLibraryW(wide.as_ptr()) };
    if handle.is_null() {
        return Err(Win32Error::last());
    }
    Ok(handle)
}

/// `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR`: also look for the module's own dependencies in the
/// directory the module was loaded from. Needs an absolute path.
pub const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
/// `LOAD_LIBRARY_SEARCH_SYSTEM32`: look for dependencies in `%windir%\system32`.
pub const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

/// True for `X:\...`, `X:/...` and `\\server\...` / `\\?\...` forms; not for `\foo` or `C:foo`.
fn is_absolute(path: &str) -> bool {
    let b = path.as_bytes();
    let sep = |c: u8| c == b'\\' || c == b'/';
    match b {
        [d, b':', c, ..] => d.is_ascii_alphabetic() && sep(*c),
        [a, c, ..] => sep(*a) && sep(*c),
        _ => false,
    }
}

/// Loads `path` via `LoadLibraryExW` with `LOAD_LIBRARY_SEARCH_*` `flags`, which replace the
/// standard search order. Unlike [`load_library`], a restricted flag set keeps the current
/// directory and `PATH` out of the module's dependency lookup.
///
/// With [`LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR`] set, `path` must be absolute. A relative one is
/// rejected here with [`Win32Error::ERROR_INVALID_PARAMETER`], before any load, because
/// Windows would otherwise resolve an already-loaded module by name and succeed.
pub fn load_library_ex(path: &str, flags: u32) -> Result<RawHandle, Win32Error> {
    if flags & LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR != 0 && !is_absolute(path) {
        return Err(Win32Error::ERROR_INVALID_PARAMETER);
    }
    let wide = to_wide(path)?;
    // SAFETY: `wide` is a valid null-terminated UTF-16 string for the duration of this call;
    // the reserved `file` argument must be null.
    let handle = unsafe { LoadLibraryExW(wide.as_ptr(), core::ptr::null_mut(), flags) };
    if handle.is_null() {
        return Err(Win32Error::last());
    }
    Ok(handle)
}

/// Resolves an exported symbol's address from an already-loaded module
/// (as returned by [`load_library`]), or `Ok(None)` if `name` isn't
/// exported. `name` must be ASCII, per `GetProcAddress`'s narrow-string
/// contract.
///
/// Rejects any embedded `'\0'` in `name` with
/// [`Win32Error::ERROR_INVALID_PARAMETER`] rather than silently truncating
/// at it — `GetProcAddress` reads a single NUL-terminated narrow string,
/// so an embedded NUL would otherwise resolve a different, truncated
/// symbol with no signal to the caller. Matches this crate's `wide::to_wide`,
/// hardened against the identical shape of bug.
///
/// # Safety
///
/// `module` must be a currently-loaded module handle (from [`load_library`]
/// or otherwise), not freed before this call.
pub unsafe fn get_proc_address(
    module: RawHandle,
    name: &str,
) -> Result<Option<*mut core::ffi::c_void>, Win32Error> {
    if name.contains('\0') {
        return Err(Win32Error::ERROR_INVALID_PARAMETER);
    }
    let mut c_name: Vec<u8> = name.bytes().collect();
    c_name.push(0);
    // SAFETY: `module` is caller-supplied per this function's own safety
    // contract; `c_name` is a valid null-terminated byte string for the
    // duration of this call.
    let proc = unsafe { GetProcAddress(module, c_name.as_ptr()) };
    Ok(if proc.is_null() { None } else { Some(proc) })
}

/// Unloads a module obtained from [`load_library`], decrementing its
/// reference count.
///
/// # Safety
///
/// `module` must be a currently-loaded, valid module handle owned by the
/// caller, not used again (by this crate or anything else) after this
/// call returns.
pub unsafe fn free_library(module: RawHandle) -> Result<(), Win32Error> {
    // SAFETY: `module` is caller-supplied per this function's own safety
    // contract.
    if unsafe { FreeLibrary(module) } == 0 {
        return Err(Win32Error::last());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_kernel32_by_name_succeeds_and_resolves_a_known_export() {
        let module = load_library("kernel32.dll").unwrap();
        assert!(!module.is_null());
        // SAFETY: `module` was just loaded above and isn't freed until
        // after this call.
        let proc = unsafe { get_proc_address(module, "GetCurrentProcessId") };
        assert!(proc.unwrap().is_some());
        unsafe { free_library(module).unwrap() };
    }

    #[test]
    fn load_library_ex_with_a_restricted_flag_set_loads_an_absolute_system_dll() {
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        let windir = std::env::var("SystemRoot").unwrap();
        let module = load_library_ex(&format!("{windir}\\System32\\kernel32.dll"), flags).unwrap();
        assert!(!module.is_null());
        unsafe { free_library(module).unwrap() };
    }

    #[test]
    fn load_library_ex_with_dll_load_dir_rejects_a_relative_path_before_loading() {
        // kernel32 is already loaded, so only a pre-call check can refuse it deterministically.
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        let err = load_library_ex("kernel32.dll", flags).unwrap_err();
        assert_eq!(err, Win32Error::ERROR_INVALID_PARAMETER);
    }

    #[test]
    fn is_absolute_accepts_drive_and_unc_forms_only() {
        for ok in [
            "C:\\a.dll",
            "c:/a.dll",
            "\\\\srv\\s\\a.dll",
            "\\\\?\\C:\\a.dll",
        ] {
            assert!(is_absolute(ok), "{ok}");
        }
        for bad in ["a.dll", "\\a.dll", "C:a.dll", ".\\a.dll", ""] {
            assert!(!is_absolute(bad), "{bad}");
        }
    }

    #[test]
    fn load_library_ex_without_dll_load_dir_accepts_a_name() {
        let module = load_library_ex("kernel32.dll", LOAD_LIBRARY_SEARCH_SYSTEM32).unwrap();
        unsafe { free_library(module).unwrap() };
    }

    #[test]
    fn loading_a_nonexistent_dll_fails() {
        let err = load_library("this_dll_does_not_exist_12345.dll");
        assert!(err.is_err());
    }

    #[test]
    fn resolving_an_unknown_symbol_returns_none() {
        let module = load_library("kernel32.dll").unwrap();
        // SAFETY: `module` was just loaded above and isn't freed until
        // after this call.
        assert!(
            unsafe { get_proc_address(module, "ThisFunctionDoesNotExist12345") }
                .unwrap()
                .is_none()
        );
        unsafe { free_library(module).unwrap() };
    }

    #[test]
    fn resolving_a_symbol_with_an_embedded_nul_is_rejected_instead_of_truncated() {
        // Before this fix, `get_proc_address` faithfully null-terminated
        // whatever bytes `name` contained (`name.bytes().collect()` then
        // `push(0)`), so an embedded NUL didn't stop the encoding — but
        // `GetProcAddress` itself reads only up to the first NUL, so a
        // caller asking for `"Real\0Fake"` would silently resolve
        // `"Real"` instead, the same class of bug `wide::to_wide` guards
        // against for `*W` calls.
        let module = load_library("kernel32.dll").unwrap();
        // SAFETY: `module` was just loaded above and isn't freed until
        // after this call.
        let err = unsafe { get_proc_address(module, "GetCurrentProcessId\0Fake") }.expect_err(
            "a symbol name with an embedded NUL should be rejected, not silently truncated",
        );
        assert_eq!(err, Win32Error::ERROR_INVALID_PARAMETER);
        unsafe { free_library(module).unwrap() };
    }
}
