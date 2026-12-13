//! The WinFsp data structures this adapter fills, declared to match `winfsp/fsctl.h`
//! (checked against the 2.2.26323 headers). Plain `repr(C)` data, no `unsafe`, so the
//! size and offset tests run on every OS. None of these hold a pointer, so their
//! layout is the same on 32-bit and 64-bit Windows.

/// `FSP_FSCTL_VOLUME_PARAMS` (the V1 layout; `version` must be its size).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct VolumeParams {
    pub version: u16,
    pub sector_size: u16,
    pub sectors_per_allocation_unit: u16,
    pub max_component_length: u16,
    pub volume_creation_time: u64,
    pub volume_serial_number: u32,
    pub transact_timeout: u32,
    pub irp_timeout: u32,
    pub irp_capacity: u32,
    pub file_info_timeout: u32,
    /// The C bit-field word; see the `FLAG_*` constants.
    pub flags: u32,
    pub prefix: [u16; 192],
    pub file_system_name: [u16; 16],
    /// The second bit-field word (which of the timeouts below are set).
    pub timeout_flags: u32,
    pub volume_info_timeout: u32,
    pub dir_info_timeout: u32,
    pub security_timeout: u32,
    pub stream_info_timeout: u32,
    pub ea_timeout: u32,
    pub fsext_control_code: u32,
    pub reserved32: [u32; 1],
    pub reserved64: [u64; 2],
}

/// `CaseSensitiveSearch`, the first bit of the flags word (MSVC fills from the low bit).
pub(crate) const FLAG_CASE_SENSITIVE_SEARCH: u32 = 1 << 0;
/// `CasePreservedNames`.
pub(crate) const FLAG_CASE_PRESERVED_NAMES: u32 = 1 << 1;
/// `UnicodeOnDisk`.
pub(crate) const FLAG_UNICODE_ON_DISK: u32 = 1 << 2;
/// `PersistentAcls`: makes Windows ask for and apply security descriptors.
pub(crate) const FLAG_PERSISTENT_ACLS: u32 = 1 << 3;
/// `ReadOnlyVolume`: the kernel refuses changes before they reach user mode.
pub(crate) const FLAG_READ_ONLY_VOLUME: u32 = 1 << 9;
/// `PostCleanupWhenModifiedOnly`.
pub(crate) const FLAG_POST_CLEANUP_WHEN_MODIFIED_ONLY: u32 = 1 << 10;

/// `UmFileContextIsUserContext2`: the context is per open handle. Without it WinFsp
/// keeps one per file, so a second open of a file would replace the first one's.
pub(crate) const FLAG_UM_FILE_CONTEXT_IS_USER_CONTEXT2: u32 = 1 << 16;

/// `FSP_FSCTL_VOLUME_INFO`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct VolumeInfo {
    pub total_size: u64,
    pub free_size: u64,
    /// In bytes, not characters.
    pub volume_label_length: u16,
    pub volume_label: [u16; 32],
}

/// `FSP_FSCTL_FILE_INFO`. Times are `FILETIME` ticks.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileInfo {
    pub file_attributes: u32,
    pub reparse_tag: u32,
    pub allocation_size: u64,
    pub file_size: u64,
    pub creation_time: u64,
    pub last_access_time: u64,
    pub last_write_time: u64,
    pub change_time: u64,
    pub index_number: u64,
    pub hard_links: u32,
    pub ea_size: u32,
}

/// The most UTF-16 units a listed name can take: a port name is at most 255 bytes, and
/// no byte sequence becomes more units than it has bytes.
pub(crate) const DIR_NAME_MAX: usize = rusty_fuse::NAME_MAX;

/// `FSP_FSCTL_DIR_INFO` with room for the longest name in place of the C flexible array.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(crate) struct DirInfo {
    /// Bytes used: the fixed header plus the name (no terminator).
    pub size: u16,
    pub file_info: FileInfo,
    /// The C union of `NextOffset` and padding.
    pub next_offset: [u64; 3],
    pub name: [u16; DIR_NAME_MAX],
}

/// The bytes before the name: `sizeof(FSP_FSCTL_DIR_INFO)`.
pub(crate) const DIR_INFO_HEADER: usize = std::mem::offset_of!(DirInfo, name);

impl DirInfo {
    /// An entry named `name`; `None` when the name does not fit.
    pub(crate) fn new(name: &[u16], file_info: FileInfo) -> Option<Self> {
        let mut entry = Self {
            size: 0,
            file_info,
            next_offset: [0; 3],
            name: [0; DIR_NAME_MAX],
        };
        entry.name.get_mut(..name.len())?.copy_from_slice(name);
        entry.size = u16::try_from(DIR_INFO_HEADER + name.len() * 2).ok()?;
        Some(entry)
    }

    /// The name's UTF-16 units.
    #[cfg(test)]
    pub(crate) fn name(&self) -> &[u16] {
        &self.name[..(usize::from(self.size) - DIR_INFO_HEADER) / 2]
    }
}

#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of};

    use super::*;

    #[test]
    fn volume_params_matches_fsctl_h() {
        // The header asserts 456 bytes for V0 and 504 for V1.
        assert_eq!(size_of::<VolumeParams>(), 504);
        assert_eq!(offset_of!(VolumeParams, timeout_flags), 456);
        assert_eq!(offset_of!(VolumeParams, volume_creation_time), 8);
        assert_eq!(offset_of!(VolumeParams, volume_serial_number), 16);
        assert_eq!(offset_of!(VolumeParams, file_info_timeout), 32);
        assert_eq!(offset_of!(VolumeParams, flags), 36);
        assert_eq!(offset_of!(VolumeParams, prefix), 40);
        assert_eq!(offset_of!(VolumeParams, file_system_name), 424);
        assert_eq!(offset_of!(VolumeParams, fsext_control_code), 480);
        assert_eq!(offset_of!(VolumeParams, reserved64), 488);
    }

    #[test]
    fn volume_info_matches_fsctl_h() {
        assert_eq!(size_of::<VolumeInfo>(), 88);
        assert_eq!(offset_of!(VolumeInfo, free_size), 8);
        assert_eq!(offset_of!(VolumeInfo, volume_label_length), 16);
        assert_eq!(offset_of!(VolumeInfo, volume_label), 18);
    }

    #[test]
    fn file_info_matches_fsctl_h() {
        assert_eq!(size_of::<FileInfo>(), 72);
        assert_eq!(offset_of!(FileInfo, allocation_size), 8);
        assert_eq!(offset_of!(FileInfo, file_size), 16);
        assert_eq!(offset_of!(FileInfo, creation_time), 24);
        assert_eq!(offset_of!(FileInfo, change_time), 48);
        assert_eq!(offset_of!(FileInfo, index_number), 56);
        assert_eq!(offset_of!(FileInfo, hard_links), 64);
        assert_eq!(offset_of!(FileInfo, ea_size), 68);
    }

    #[test]
    fn dir_info_matches_fsctl_h() {
        assert_eq!(DIR_INFO_HEADER, 104);
        assert_eq!(offset_of!(DirInfo, file_info), 8);
        assert_eq!(offset_of!(DirInfo, next_offset), 80);
    }

    #[test]
    fn dir_info_size_counts_the_name_and_refuses_an_overlong_one() {
        let name = [u16::from(b'a'); 3];
        let entry = DirInfo::new(&name, FileInfo::default()).expect("fits");
        assert_eq!(usize::from(entry.size), 104 + 6);
        assert_eq!(entry.name(), name);
        assert!(DirInfo::new(&[1; DIR_NAME_MAX], FileInfo::default()).is_some());
        assert!(DirInfo::new(&[1; DIR_NAME_MAX + 1], FileInfo::default()).is_none());
    }
}
