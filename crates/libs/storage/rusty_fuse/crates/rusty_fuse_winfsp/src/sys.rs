//! Windows-only: loads the WinFsp DLL. All `unsafe` in this crate lives here.

#![allow(unsafe_code)]

use rusty_win32::dynlib::{free_library, load_library};
use rusty_win32::handle::RawHandle;

use crate::{dll_name, MountError};

/// A loaded WinFsp DLL; unloaded on drop.
#[derive(Debug)]
pub struct Driver {
    module: RawHandle,
}

impl Driver {
    /// Loads the WinFsp DLL by name from the standard DLL search order.
    ///
    /// # Errors
    /// [`MountError::DriverMissing`] when it cannot be loaded.
    pub fn load() -> Result<Self, MountError> {
        let dll = dll_name();
        match load_library(dll) {
            Ok(module) => Ok(Self { module }),
            Err(e) => Err(MountError::DriverMissing {
                dll,
                code: e.code(),
            }),
        }
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        // SAFETY: `module` came from `load_library`, is owned by this value and
        // is not used after drop. A failed unload has no recovery, so it is ignored.
        let _ = unsafe { free_library(self.module) };
    }
}
