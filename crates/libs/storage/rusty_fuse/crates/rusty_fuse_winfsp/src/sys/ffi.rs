//! The WinFsp types that carry pointers, and the DLL exports used, declared to match
//! `winfsp/winfsp.h` (checked against the 2.2.26323 headers).
//!
//! WinFsp declares its API and callbacks with no calling convention, which is `__cdecl`
//! on x86 and the only convention on x64 and ARM64: `extern "C"` on all three.

use core::ffi::c_void;

use crate::abi::{DirInfo, FileInfo, VolumeInfo, VolumeParams};

/// `NTSTATUS`.
pub(super) type Status = i32;

/// The start of `FSP_FILE_SYSTEM`; only these fields are touched, always through the
/// pointer WinFsp allocated.
#[repr(C)]
pub(super) struct FileSystem {
    pub version: u16,
    pub user_context: *mut c_void,
}

pub(super) type GetVolumeInfo = unsafe extern "C" fn(*mut FileSystem, *mut VolumeInfo) -> Status;
pub(super) type GetSecurityByName =
    unsafe extern "C" fn(*mut FileSystem, *mut u16, *mut u32, *mut c_void, *mut usize) -> Status;
pub(super) type Open = unsafe extern "C" fn(
    *mut FileSystem,
    *mut u16,
    u32,
    u32,
    *mut *mut c_void,
    *mut FileInfo,
) -> Status;
pub(super) type Create = unsafe extern "C" fn(
    *mut FileSystem,
    *mut u16,
    u32,
    u32,
    u32,
    *mut c_void,
    u64,
    *mut *mut c_void,
    *mut FileInfo,
) -> Status;
pub(super) type Overwrite =
    unsafe extern "C" fn(*mut FileSystem, *mut c_void, u32, u8, u64, *mut FileInfo) -> Status;
pub(super) type Write = unsafe extern "C" fn(
    *mut FileSystem,
    *mut c_void,
    *mut c_void,
    u64,
    u32,
    u8,
    u8,
    *mut u32,
    *mut FileInfo,
) -> Status;
pub(super) type Flush = unsafe extern "C" fn(*mut FileSystem, *mut c_void, *mut FileInfo) -> Status;
pub(super) type SetBasicInfo = unsafe extern "C" fn(
    *mut FileSystem,
    *mut c_void,
    u32,
    u64,
    u64,
    u64,
    u64,
    *mut FileInfo,
) -> Status;
pub(super) type SetFileSize =
    unsafe extern "C" fn(*mut FileSystem, *mut c_void, u64, u8, *mut FileInfo) -> Status;
pub(super) type SetSecurity =
    unsafe extern "C" fn(*mut FileSystem, *mut c_void, u32, *mut c_void) -> Status;
pub(super) type Rename =
    unsafe extern "C" fn(*mut FileSystem, *mut c_void, *mut u16, *mut u16, u8) -> Status;
pub(super) type Cleanup = unsafe extern "C" fn(*mut FileSystem, *mut c_void, *mut u16, u32);
pub(super) type CanDelete = unsafe extern "C" fn(*mut FileSystem, *mut c_void, *mut u16) -> Status;
pub(super) type Close = unsafe extern "C" fn(*mut FileSystem, *mut c_void);
pub(super) type Read =
    unsafe extern "C" fn(*mut FileSystem, *mut c_void, *mut c_void, u64, u32, *mut u32) -> Status;
pub(super) type GetFileInfo =
    unsafe extern "C" fn(*mut FileSystem, *mut c_void, *mut FileInfo) -> Status;
pub(super) type GetSecurity =
    unsafe extern "C" fn(*mut FileSystem, *mut c_void, *mut c_void, *mut usize) -> Status;
pub(super) type ReadDirectory = unsafe extern "C" fn(
    *mut FileSystem,
    *mut c_void,
    *mut u16,
    *mut u16,
    *mut c_void,
    u32,
    *mut u32,
) -> Status;

/// A slot this adapter leaves null. WinFsp answers `STATUS_INVALID_DEVICE_REQUEST` for
/// it, which also refuses.
pub(super) type Unused = Option<unsafe extern "C" fn()>;

/// `FSP_FILE_SYSTEM_INTERFACE`: 64 function pointers in header order.
#[repr(C)]
pub(super) struct Interface {
    pub get_volume_info: Option<GetVolumeInfo>,
    pub set_volume_label: Unused,
    pub get_security_by_name: Option<GetSecurityByName>,
    pub create: Option<Create>,
    pub open: Option<Open>,
    pub overwrite: Option<Overwrite>,
    pub cleanup: Option<Cleanup>,
    pub close: Option<Close>,
    pub read: Option<Read>,
    pub write: Option<Write>,
    pub flush: Option<Flush>,
    pub get_file_info: Option<GetFileInfo>,
    pub set_basic_info: Option<SetBasicInfo>,
    pub set_file_size: Option<SetFileSize>,
    pub can_delete: Option<CanDelete>,
    pub rename: Option<Rename>,
    pub get_security: Option<GetSecurity>,
    pub set_security: Option<SetSecurity>,
    pub read_directory: Option<ReadDirectory>,
    /// `ResolveReparsePoints` through `DispatcherStopped`.
    pub unused: [Unused; 14],
    pub reserved: [Unused; 31],
}

impl Interface {
    /// Every slot null.
    pub(super) const EMPTY: Self = Self {
        get_volume_info: None,
        set_volume_label: None,
        get_security_by_name: None,
        create: None,
        open: None,
        overwrite: None,
        cleanup: None,
        close: None,
        read: None,
        write: None,
        flush: None,
        get_file_info: None,
        set_basic_info: None,
        set_file_size: None,
        can_delete: None,
        rename: None,
        get_security: None,
        set_security: None,
        read_directory: None,
        unused: [None; 14],
        reserved: [None; 31],
    };
}

pub(super) type FileSystemCreate = unsafe extern "C" fn(
    *const u16,
    *const VolumeParams,
    *const Interface,
    *mut *mut FileSystem,
) -> Status;
pub(super) type FileSystemDelete = unsafe extern "C" fn(*mut FileSystem);
pub(super) type SetMountPoint = unsafe extern "C" fn(*mut FileSystem, *const u16) -> Status;
pub(super) type StartDispatcher = unsafe extern "C" fn(*mut FileSystem, u32) -> Status;
pub(super) type StopDispatcher = unsafe extern "C" fn(*mut FileSystem);
pub(super) type AddDirInfo = unsafe extern "C" fn(*const DirInfo, *mut c_void, u32, *mut u32) -> u8;

#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of};

    use super::*;

    #[test]
    fn interface_is_64_pointers_in_header_order() {
        let slot = size_of::<usize>();
        assert_eq!(size_of::<Interface>(), 64 * slot);
        assert_eq!(offset_of!(Interface, get_volume_info), 0);
        assert_eq!(offset_of!(Interface, get_security_by_name), 2 * slot);
        assert_eq!(offset_of!(Interface, create), 3 * slot);
        assert_eq!(offset_of!(Interface, open), 4 * slot);
        assert_eq!(offset_of!(Interface, overwrite), 5 * slot);
        assert_eq!(offset_of!(Interface, cleanup), 6 * slot);
        assert_eq!(offset_of!(Interface, close), 7 * slot);
        assert_eq!(offset_of!(Interface, write), 9 * slot);
        assert_eq!(offset_of!(Interface, flush), 10 * slot);
        assert_eq!(offset_of!(Interface, set_basic_info), 12 * slot);
        assert_eq!(offset_of!(Interface, set_file_size), 13 * slot);
        assert_eq!(offset_of!(Interface, rename), 15 * slot);
        assert_eq!(offset_of!(Interface, set_security), 17 * slot);
        assert_eq!(offset_of!(Interface, read), 8 * slot);
        assert_eq!(offset_of!(Interface, get_file_info), 11 * slot);
        assert_eq!(offset_of!(Interface, can_delete), 14 * slot);
        assert_eq!(offset_of!(Interface, get_security), 16 * slot);
        assert_eq!(offset_of!(Interface, read_directory), 18 * slot);
        assert_eq!(offset_of!(Interface, unused), 19 * slot);
        assert_eq!(offset_of!(Interface, reserved), 33 * slot);
    }

    #[test]
    fn file_system_prefix_matches_winfsp_h() {
        assert_eq!(offset_of!(FileSystem, version), 0);
        assert_eq!(offset_of!(FileSystem, user_context), size_of::<usize>());
    }
}
