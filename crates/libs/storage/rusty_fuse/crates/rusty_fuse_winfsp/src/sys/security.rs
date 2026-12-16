//! The security descriptors a mount answers with.

use core::ffi::c_void;

use crate::MountError;

/// Owner and group Administrators; everyone may read and traverse, nothing more. The
/// read-only volume flag alone is not enough: with a full-access ACL Windows grants write
/// and delete opens, and reports a delete as done although nothing was deleted.
const READ_ONLY_SDDL: &str = "O:BAG:BAD:P(A;;FRFX;;;WD)";
const SDDL_REVISION_1: u32 = 1;
const TOKEN_QUERY: u32 = 0x8;
/// `TokenUser` of `TOKEN_INFORMATION_CLASS`.
const TOKEN_USER: i32 = 1;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        string: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
    fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
    fn GetTokenInformation(
        token: *mut c_void,
        class: i32,
        information: *mut c_void,
        length: u32,
        needed: *mut u32,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut c_void;
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
    fn GetLastError() -> u32;
}

/// The failure of `call`, with the calling thread's last error.
fn failed(call: &'static str) -> MountError {
    // SAFETY: reads the calling thread's last error; no preconditions.
    let status = unsafe { GetLastError() };
    MountError::Winfsp { call, status }
}

/// A self-relative security descriptor built from `sddl`.
fn descriptor(sddl: &str) -> Result<Vec<u8>, MountError> {
    let sddl: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
    let mut descriptor = core::ptr::null_mut();
    let mut size = 0;
    // SAFETY: `sddl` is NUL-terminated and both out pointers are valid for this call.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            &mut size,
        )
    };
    if ok == 0 {
        return Err(failed(
            "ConvertStringSecurityDescriptorToSecurityDescriptorW",
        ));
    }
    // SAFETY: on success `descriptor` points at `size` initialized bytes.
    let bytes = unsafe { std::slice::from_raw_parts(descriptor.cast::<u8>(), size as usize) };
    let owned = bytes.to_vec();
    // SAFETY: `descriptor` was allocated by the conversion with LocalAlloc and is not
    // used again.
    unsafe { LocalFree(descriptor) };
    Ok(owned)
}

/// The user SID of `token`, as `S-1-...`.
fn user_of(token: *mut c_void) -> Result<String, MountError> {
    // Room for a TOKEN_USER and the longest SID, aligned for the pointer it starts with.
    let mut information = [0_u64; 16];
    let mut needed = 0;
    // SAFETY: `information` is writable for its size and `needed` is a valid out
    // pointer.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TOKEN_USER,
            information.as_mut_ptr().cast(),
            std::mem::size_of_val(&information) as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return Err(failed("GetTokenInformation"));
    }
    // SAFETY: on success the buffer holds a TOKEN_USER, whose first field is the SID
    // pointer, into the same buffer.
    let sid = unsafe { information.as_ptr().cast::<*mut c_void>().read() };
    // SAFETY: `sid` is the valid SID just returned, and `information` is still alive.
    unsafe { rusty_win32::security::sid_to_string(sid) }.map_err(|e| MountError::Winfsp {
        call: "ConvertSidToStringSidW",
        status: e.code(),
    })
}

fn current_user() -> Result<String, MountError> {
    let mut token = core::ptr::null_mut();
    // SAFETY: the pseudo-handle of this process needs no closing, and `token` is a valid
    // out pointer.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(failed("OpenProcessToken"));
    }
    let user = user_of(token);
    // SAFETY: `token` was just opened and is not used again.
    unsafe { CloseHandle(token) };
    user
}

/// What a node's security query is answered with.
pub(super) struct Descriptors {
    /// For a node that cannot change.
    fixed: Vec<u8>,
    /// For one that can, on a writable mount.
    changeable: Option<Vec<u8>>,
}

impl Descriptors {
    pub(super) fn read_only() -> Result<Self, MountError> {
        Ok(Self {
            fixed: descriptor(READ_ONLY_SDDL)?,
            changeable: None,
        })
    }

    /// Owned by the user running this process, who alone may change what can change.
    pub(super) fn owned_by_this_user() -> Result<Self, MountError> {
        let user = current_user()?;
        let owner = format!("O:{user}G:{user}D:P");
        Ok(Self {
            fixed: descriptor(&format!("{owner}(A;;FRFX;;;WD)"))?,
            changeable: Some(descriptor(&format!(
                "{owner}(A;;FA;;;{user})(A;;FRFX;;;WD)"
            ))?),
        })
    }

    pub(super) fn of(&self, may_change: bool) -> &[u8] {
        match &self.changeable {
            Some(changeable) if may_change => changeable,
            _ => &self.fixed,
        }
    }
}
