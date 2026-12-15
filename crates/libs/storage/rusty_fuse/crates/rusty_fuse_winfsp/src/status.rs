//! The port's `Errno` as the NTSTATUS WinFsp wants back from a callback.

use rusty_fuse::Errno;

/// An NTSTATUS value (the high bit set means error).
pub type Ntstatus = u32;

/// Maps a port error to an NTSTATUS. Values are from `ntstatus.h`; the Windows
/// trial confirms them against a real mount.
#[must_use]
pub const fn ntstatus(e: Errno) -> Ntstatus {
    match e {
        Errno::NoEnt => 0xC000_0034,  // STATUS_OBJECT_NAME_NOT_FOUND
        Errno::NotDir => 0xC000_0103, // STATUS_NOT_A_DIRECTORY
        Errno::IsDir => 0xC000_00BA,  // STATUS_FILE_IS_A_DIRECTORY
        Errno::Access | Errno::Perm => 0xC000_0022, // STATUS_ACCESS_DENIED
        Errno::Inval => 0xC000_000D,  // STATUS_INVALID_PARAMETER
        Errno::NameTooLong => 0xC000_0106, // STATUS_NAME_TOO_LONG
        Errno::Stale => 0xC000_0098,  // STATUS_FILE_INVALID
        Errno::BadHandle => 0xC000_0008, // STATUS_INVALID_HANDLE
        Errno::ReadOnly => 0xC000_00A2, // STATUS_MEDIA_WRITE_PROTECTED
        Errno::NotSupported => 0xC000_00BB, // STATUS_NOT_SUPPORTED
        Errno::Conflict => 0xC000_0043, // STATUS_SHARING_VIOLATION
        Errno::FileTooLarge => 0xC000_0904, // STATUS_FILE_TOO_LARGE
        Errno::Exists => 0xC000_0035, // STATUS_OBJECT_NAME_COLLISION
        Errno::NotEmpty => 0xC000_0101, // STATUS_DIRECTORY_NOT_EMPTY
        Errno::Io => 0xC000_00E9,     // STATUS_UNEXPECTED_IO_ERROR
        _ => 0xC000_0001,             // STATUS_UNSUCCESSFUL: Errno is non_exhaustive
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Errno; 16] = [
        Errno::NoEnt,
        Errno::NotDir,
        Errno::IsDir,
        Errno::Access,
        Errno::Perm,
        Errno::Inval,
        Errno::NameTooLong,
        Errno::Stale,
        Errno::BadHandle,
        Errno::ReadOnly,
        Errno::NotSupported,
        Errno::Conflict,
        Errno::FileTooLarge,
        Errno::Exists,
        Errno::NotEmpty,
        Errno::Io,
    ];

    #[test]
    fn every_errno_maps_to_an_error_status_other_than_the_fallback() {
        for e in ALL {
            let s = ntstatus(e);
            assert!(
                s & 0xC000_0000 == 0xC000_0000,
                "{e:?} -> {s:#x} is not an error status"
            );
            assert_ne!(s, 0xC000_0001, "{e:?} hit the fallback arm");
        }
    }

    #[test]
    fn spot_checks() {
        assert_eq!(ntstatus(Errno::NoEnt), 0xC000_0034);
        assert_eq!(ntstatus(Errno::ReadOnly), 0xC000_00A2);
        assert_eq!(ntstatus(Errno::Access), ntstatus(Errno::Perm));
    }
}
