//! Windows-only: loads the WinFsp DLL from its install directory. All `unsafe`
//! in this crate lives here.

#![allow(unsafe_code)]

use rusty_win32::dynlib::{free_library, load_library};
use rusty_win32::handle::RawHandle;
use rusty_win32::registry::{
    close_key, open_key, query_value, RegistryValue, HKEY_LOCAL_MACHINE, KEY_READ,
};

use crate::{dll_name, dll_path, MountError};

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
    /// names. It never searches the current directory or `PATH`, so a planted
    /// `winfsp-x64.dll` cannot be run in place of the driver's.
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
        load_library(&path)
            .map(|module| Self { module })
            .map_err(|e| missing(e.code()))
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        // SAFETY: `module` came from `load_library`, is owned by this value and
        // is not used after drop. A failed unload has no recovery, so it is ignored.
        let _ = unsafe { free_library(self.module) };
    }
}
