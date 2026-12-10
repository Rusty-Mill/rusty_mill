//! WinFsp adapter for `rusty_fuse` (Windows; Tier A under ADR-0014).
//!
//! Skeleton only: it can find and load the WinFsp DLL and says plainly when
//! the driver is absent. It serves no filesystem yet. The pure parts (status
//! mapping, DLL naming, the licence notice) build and test on every OS; all
//! `unsafe` lives in the Windows-only `sys` module.
//!
//! WinFsp is bound at run time (`LoadLibrary`), never linked, and the
//! workspace never redistributes it (ADR-0014).

#![deny(unsafe_code)]

mod driver;
mod status;
#[cfg(windows)]
mod sys;

pub use driver::{dll_name, dll_path, ATTRIBUTION, WINFSP_URL};
pub use status::{ntstatus, Ntstatus};

/// Why the adapter could not start.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum MountError {
    /// The WinFsp DLL is not installed or not loadable. Callers fall back to `export`.
    DriverMissing {
        /// The DLL looked for.
        dll: &'static str,
        /// The Win32 error code from the loader.
        code: u32,
    },
    /// This build is not for Windows.
    UnsupportedOs,
}

impl std::fmt::Display for MountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DriverMissing { dll, code } => {
                write!(f, "WinFsp driver missing: cannot load {dll} (Win32 error {code}); install it from {WINFSP_URL}")
            }
            Self::UnsupportedOs => f.write_str("the WinFsp adapter only works on Windows"),
        }
    }
}

impl std::error::Error for MountError {}

/// A loaded WinFsp DLL. Dropping it unloads the library.
#[cfg(windows)]
pub use sys::Driver;

/// Checks that the WinFsp DLL loads, without mounting anything.
///
/// # Errors
/// [`MountError::DriverMissing`] when it does not, [`MountError::UnsupportedOs`] off Windows.
pub fn probe() -> Result<(), MountError> {
    #[cfg(windows)]
    {
        sys::Driver::load().map(drop)
    }
    #[cfg(not(windows))]
    {
        Err(MountError::UnsupportedOs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_names_dll_and_fix() {
        let e = MountError::DriverMissing {
            dll: "winfsp-x64.dll",
            code: 126,
        };
        let s = e.to_string();
        assert!(s.contains("winfsp-x64.dll") && s.contains("126") && s.contains(WINFSP_URL));
    }

    #[cfg(not(windows))]
    #[test]
    fn probe_is_unsupported_off_windows() {
        assert_eq!(probe(), Err(MountError::UnsupportedOs));
    }
}
