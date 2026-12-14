//! WinFsp adapter for `rusty_fuse` (Windows; Tier A under ADR-0014).
//!
//! `mount_ro` serves a read-only [`rusty_fuse::Filesystem`] on a drive letter or
//! directory. The volume is flagged read-only and nothing on it can change.
//! `mount_rw` serves a [`rusty_fuse::Writable`] one, whose files can be edited and
//! created; deleting and renaming are not supported yet (D1110, D1112).
//! Paths are case-sensitive, as the port's names are (the owner's decision,
//! 2026-12-13). Symlinks and names Windows cannot spell are not shown;
//! `Mount::skipped` lists what a listing left out. Where the mount differs from NTFS
//! or the port is recorded in `docs/projects/rusty_fuse/divergences.md`.
//!
//! The pure parts (status mapping, DLL naming, the licence notice, the callback logic)
//! build and test on every OS; all `unsafe` lives in the Windows-only `sys` module.
//! Mount tests need the driver and skip themselves without it.
//!
//! WinFsp is bound at run time (`LoadLibrary`), never linked, and the
//! workspace never redistributes it (ADR-0014).
//!
//! WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos,
//! <https://github.com/winfsp/winfsp>.

#![deny(unsafe_code)]

#[cfg(any(test, all(windows, feature = "winfsp")))]
// Only the Windows mount uses all of it; elsewhere it is built for the tests.
#[cfg_attr(not(all(windows, feature = "winfsp")), allow(dead_code))]
mod abi;
mod driver;
mod status;
#[cfg(all(windows, feature = "winfsp"))]
mod sys;
#[cfg(any(test, all(windows, feature = "winfsp")))]
// Only the Windows mount uses all of it; elsewhere it is built for the tests.
#[cfg_attr(not(all(windows, feature = "winfsp")), allow(dead_code))]
mod volume;
#[cfg(any(test, all(windows, feature = "winfsp")))]
// Only the Windows mount uses all of it; elsewhere it is built for the tests.
#[cfg_attr(not(all(windows, feature = "winfsp")), allow(dead_code))]
mod wtf8;

pub use driver::{dll_name, dll_path, ATTRIBUTION, LOAD_FLAGS, WINFSP_URL};
pub use status::{ntstatus, Ntstatus};

/// A directory entry the mount does not show: a symlink, or a name Windows cannot spell.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Skipped {
    /// The directory that holds it.
    pub directory: rusty_fuse::NodeId,
    /// Its name, as the backend gave it.
    pub name: Vec<u8>,
}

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
    /// The loaded DLL lacks a function the adapter needs (a WinFsp too old).
    MissingExport {
        /// The function looked for.
        symbol: &'static str,
    },
    /// The mount point is empty or holds a NUL.
    InvalidMountPoint,
    /// A call made while mounting failed.
    Winfsp {
        /// The function that failed.
        call: &'static str,
        /// Its NTSTATUS, or the Win32 error for a Windows call.
        status: u32,
    },
    /// This build is not for Windows.
    UnsupportedOs,
    /// Built without the `winfsp` feature (ADR-0014); nothing is loaded.
    FeatureDisabled,
}

impl std::fmt::Display for MountError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DriverMissing { dll, code } => {
                write!(f, "WinFsp driver missing: cannot load {dll} (Win32 error {code}); install it from {WINFSP_URL}")
            }
            Self::MissingExport { symbol } => {
                write!(
                    f,
                    "the installed WinFsp has no {symbol}; update it from {WINFSP_URL}"
                )
            }
            Self::InvalidMountPoint => f.write_str("the mount point is empty or holds a NUL"),
            Self::Winfsp { call, status } => write!(f, "{call} failed with {status:#010x}"),
            Self::UnsupportedOs => f.write_str("the WinFsp adapter only works on Windows"),
            Self::FeatureDisabled => f.write_str("built without the `winfsp` feature"),
        }
    }
}

impl std::error::Error for MountError {}

/// A loaded WinFsp DLL (dropping it unloads the library), and the two mounts.
#[cfg(all(windows, feature = "winfsp"))]
pub use sys::{mount_ro, mount_rw, Driver, Mount};

/// Checks that the WinFsp DLL loads, without mounting anything.
///
/// # Errors
/// [`MountError::DriverMissing`] when it does not, [`MountError::UnsupportedOs`] off Windows,
/// [`MountError::FeatureDisabled`] when built without the `winfsp` feature.
pub fn probe() -> Result<(), MountError> {
    #[cfg(not(windows))]
    {
        Err(MountError::UnsupportedOs)
    }
    #[cfg(all(windows, not(feature = "winfsp")))]
    {
        Err(MountError::FeatureDisabled)
    }
    #[cfg(all(windows, feature = "winfsp"))]
    {
        sys::Driver::load().map(drop)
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

    #[test]
    fn mount_errors_name_what_failed() {
        let export = MountError::MissingExport { symbol: "FspX" };
        assert!(export.to_string().contains("FspX"));
        let call = MountError::Winfsp {
            call: "FspFileSystemSetMountPoint",
            status: 0xC000_0035,
        };
        let text = call.to_string();
        assert!(text.contains("FspFileSystemSetMountPoint") && text.contains("0xc0000035"));
        assert!(MountError::InvalidMountPoint
            .to_string()
            .contains("mount point"));
    }

    #[test]
    fn feature_disabled_error_names_the_feature() {
        assert!(MountError::FeatureDisabled.to_string().contains("winfsp"));
    }

    #[cfg(not(windows))]
    #[test]
    fn probe_is_unsupported_off_windows() {
        assert_eq!(probe(), Err(MountError::UnsupportedOs));
    }
}

#[cfg(all(test, windows, not(feature = "winfsp")))]
mod feature_off_tests {
    #[test]
    fn probe_refuses_without_loading_when_the_feature_is_off() {
        assert_eq!(super::probe(), Err(super::MountError::FeatureDisabled));
    }
}
