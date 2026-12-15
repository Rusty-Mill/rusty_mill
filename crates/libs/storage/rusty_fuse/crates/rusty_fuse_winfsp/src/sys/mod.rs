//! Windows-only: loads the WinFsp DLL from its install directory and serves a mount
//! through it. All `unsafe` in this crate lives under this module.

#![allow(unsafe_code)]

mod ffi;
mod host;
mod security;

pub use host::{mount_ro, mount_rw, Mount};

use rusty_win32::dynlib::{free_library, get_proc_address, load_library_ex};
use rusty_win32::handle::RawHandle;
use rusty_win32::registry::{
    close_key, open_key, query_value, RegistryValue, HKEY_LOCAL_MACHINE, KEY_READ,
};

use crate::{dll_name, dll_path, MountError, LOAD_FLAGS};

const ERROR_FILE_NOT_FOUND: u32 = 2;
/// WinFsp's installer records its directory under the 32-bit view (it is a 32-bit MSI);
/// the plain key is for a 32-bit process on 32-bit Windows.
const KEYS: [&str; 2] = ["SOFTWARE\\WOW6432Node\\WinFsp", "SOFTWARE\\WinFsp"];

/// A loaded WinFsp DLL; unloaded on drop.
#[derive(Debug)]
pub struct Driver {
    module: RawHandle,
}

fn install_dir() -> Option<String> {
    KEYS.iter().find_map(|subkey| {
        // SAFETY: HKEY_LOCAL_MACHINE is a predefined root; the opened key is closed below.
        let key = unsafe { open_key(HKEY_LOCAL_MACHINE, subkey, KEY_READ) }.ok()?;
        // SAFETY: `key` was just opened and is still open.
        let value = unsafe { query_value(key, "InstallDir") };
        // SAFETY: `key` is open and not used after this call.
        let _ = unsafe { close_key(key) };
        match value {
            Ok(RegistryValue::Sz(dir) | RegistryValue::ExpandSz(dir)) => Some(dir),
            _ => None,
        }
    })
}

impl Driver {
    /// Loads the WinFsp DLL by absolute path from the installation the registry
    /// names, with the loader restricted to that directory and System32
    /// ([`LOAD_FLAGS`]). Neither the DLL nor its dependencies are searched for in the
    /// current directory or on `PATH`, so a planted DLL cannot run in their place.
    ///
    /// # Errors
    /// [`MountError::DriverMissing`] when WinFsp is not installed or the DLL cannot be loaded.
    pub fn load() -> Result<Self, MountError> {
        let dll = dll_name();
        let missing = |code| MountError::DriverMissing { dll, code };
        let path = install_dir()
            .and_then(|d| dll_path(&d))
            .ok_or_else(|| missing(ERROR_FILE_NOT_FOUND))?;
        if !std::path::Path::new(&path).is_file() {
            return Err(missing(ERROR_FILE_NOT_FOUND));
        }
        load_library_ex(&path, LOAD_FLAGS)
            .map(|module| Self { module })
            .map_err(|e| missing(e.code()))
    }

    /// The address of an export of the loaded DLL.
    fn export(&self, symbol: &'static str) -> Result<*mut core::ffi::c_void, MountError> {
        // SAFETY: `module` is loaded for as long as `self` lives.
        match unsafe { get_proc_address(self.module, symbol) } {
            Ok(Some(address)) => Ok(address),
            _ => Err(MountError::MissingExport { symbol }),
        }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        // SAFETY: `module` came from `load_library_ex`, is owned by this value and
        // is not used after drop. A failed unload has no recovery, so it is ignored.
        let _ = unsafe { free_library(self.module) };
    }
}
