//! The mounted filesystem: the callbacks WinFsp calls, and the [`Mount`] that owns them.
//! Each callback only converts pointers and calls [`Volume`].

use core::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use std::time::SystemTime;

use rusty_fuse::{Errno, Filesystem, Writable};

use super::ffi::{self, FileSystem, Interface, Status};
use super::{security, Driver};
use crate::abi::{self, DirInfo, FileInfo, VolumeInfo, VolumeParams};
use crate::volume::{filetime, Volume};
use crate::{ntstatus, MountError, Ntstatus, Skipped};

const SUCCESS: Status = 0;
/// `STATUS_BUFFER_OVERFLOW`: the security descriptor buffer is too small.
const BUFFER_OVERFLOW: Ntstatus = 0x8000_0005;
/// `FSP_FSCTL_DISK_DEVICE_NAME`.
const DISK_DEVICE: &str = "WinFsp.Disk";
const FILE_SYSTEM_NAME: &str = "rusty_fuse";
/// The capacity a writable volume reports. The port knows none; with zero free
/// space Windows programs refuse to save (divergences.md).
const NOMINAL_CAPACITY: u64 = 1 << 30;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// What the callbacks reach through `FSP_FILE_SYSTEM::UserContext`.
struct Context {
    volume: Volume,
    security: security::Descriptors,
    add_dir_info: ffi::AddDirInfo,
    created: u64,
}

/// The context of the mount a callback was called for.
///
/// # Safety
/// `fs` must be the file system pointer WinFsp passed to a callback of a live [`Mount`],
/// and the reference must not outlive that callback.
unsafe fn context<'a>(fs: *mut FileSystem) -> Option<&'a Context> {
    // SAFETY: per this function's contract `fs` is live, and `user_context` was set to a
    // `Context` that outlives the dispatcher.
    unsafe { (*fs).user_context.cast::<Context>().as_ref() }
}

/// Runs a callback body and turns its result into the status to return. A panic in a
/// backend must not unwind into WinFsp, so it becomes an I/O error.
fn run(context: Option<&Context>, body: impl FnOnce(&Context) -> Result<(), Ntstatus>) -> Status {
    let Some(context) = context else {
        return ntstatus(Errno::Io) as Status;
    };
    match catch_unwind(AssertUnwindSafe(|| body(context))) {
        Ok(Ok(())) => SUCCESS,
        Ok(Err(status)) => status as Status,
        Err(_) => ntstatus(Errno::Io) as Status,
    }
}

/// The units of a NUL-terminated string, without the NUL.
///
/// # Safety
/// `text` must be non-null and NUL-terminated, and stay valid for `'a`.
unsafe fn units<'a>(text: *const u16) -> &'a [u16] {
    let mut len = 0;
    // SAFETY: every unit up to and including the NUL is readable, and the loop stops at it.
    while unsafe { *text.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: the `len` units just walked are initialized and valid for `'a`.
    unsafe { std::slice::from_raw_parts(text, len) }
}

/// Answers a security query: copies the descriptor when `buffer` is large enough and
/// reports its size either way.
///
/// # Safety
/// `size` must be null or valid; when both are non-null `buffer` must hold `*size` bytes.
unsafe fn give_security(
    security: &[u8],
    buffer: *mut c_void,
    size: *mut usize,
) -> Result<(), Ntstatus> {
    // SAFETY: `size` is null or valid per this function's contract.
    let Some(size) = (unsafe { size.as_mut() }) else {
        return Ok(());
    };
    let capacity = std::mem::replace(size, security.len());
    if capacity < security.len() {
        return Err(BUFFER_OVERFLOW);
    }
    if !buffer.is_null() {
        // SAFETY: `buffer` holds `capacity` bytes, at least `security.len()`, and does
        // not overlap the context's own copy.
        unsafe {
            std::ptr::copy_nonoverlapping(security.as_ptr(), buffer.cast::<u8>(), security.len());
        }
    }
    Ok(())
}

unsafe extern "C" fn get_volume_info(fs: *mut FileSystem, out: *mut VolumeInfo) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        let capacity = match context.volume.takes_changes() {
            true => NOMINAL_CAPACITY,
            false => 0,
        };
        let mut label = [0; 32];
        let name = FILE_SYSTEM_NAME.encode_utf16();
        let mut bytes = 0;
        for (slot, unit) in label.iter_mut().zip(name) {
            *slot = unit;
            bytes += 2;
        }
        // SAFETY: `out` is WinFsp's buffer for one VolumeInfo.
        unsafe {
            out.write(VolumeInfo {
                total_size: capacity,
                free_size: capacity,
                volume_label_length: bytes,
                volume_label: label,
            });
        }
        Ok(())
    })
}

unsafe extern "C" fn get_security_by_name(
    fs: *mut FileSystem,
    name: *mut u16,
    attributes: *mut u32,
    security: *mut c_void,
    security_size: *mut usize,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        // SAFETY: WinFsp passes a NUL-terminated path valid for this call.
        let (info, may_change) = context.volume.stat(unsafe { units(name) })?;
        // SAFETY: `attributes` is null or valid for one u32.
        if let Some(out) = unsafe { attributes.as_mut() } {
            *out = info.file_attributes;
        }
        // SAFETY: WinFsp passes `security_size` null or holding the capacity of
        // `security`.
        unsafe { give_security(context.security.of(may_change), security, security_size) }
    })
}

/// Hands WinFsp an opened node.
///
/// # Safety
/// `file_context` and `info` must be valid out pointers.
unsafe fn give_open(
    (handle, opened): (u64, FileInfo),
    file_context: *mut *mut c_void,
    info: *mut FileInfo,
) {
    // SAFETY: both are valid out pointers. The context value is an id, never
    // dereferenced; ids are small and sequential, so they fit a pointer.
    unsafe {
        file_context.write(handle as usize as *mut c_void);
        info.write(opened);
    }
}

/// Writes the information a callback answers with.
///
/// # Safety
/// `out` must be valid for one `FileInfo`.
unsafe fn give_info(info: FileInfo, out: *mut FileInfo) -> Result<(), Ntstatus> {
    // SAFETY: `out` is valid per this function's contract.
    unsafe { out.write(info) };
    Ok(())
}

unsafe extern "C" fn open(
    fs: *mut FileSystem,
    name: *mut u16,
    create_options: u32,
    granted_access: u32,
    file_context: *mut *mut c_void,
    info: *mut FileInfo,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        // SAFETY: WinFsp passes a NUL-terminated path valid for this call.
        let path = unsafe { units(name) };
        let opened = context.volume.open(path, create_options, granted_access)?;
        // SAFETY: WinFsp passes valid out pointers.
        unsafe { give_open(opened, file_context, info) };
        Ok(())
    })
}

// On a read-only mount the ACL stops an ordinary caller before these; the volume
// refuses whoever gets past it (backup or restore privilege). WinFsp also refuses every
// open unless `Create`, `Open` and `Overwrite` are all present.

unsafe extern "C" fn create(
    fs: *mut FileSystem,
    name: *mut u16,
    create_options: u32,
    _granted_access: u32,
    _file_attributes: u32,
    _security: *mut c_void,
    _allocation_size: u64,
    file_context: *mut *mut c_void,
    info: *mut FileInfo,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        // SAFETY: WinFsp passes a NUL-terminated path valid for this call.
        let path = unsafe { units(name) };
        let opened = context.volume.create(path, create_options)?;
        // SAFETY: WinFsp passes valid out pointers.
        unsafe { give_open(opened, file_context, info) };
        Ok(())
    })
}

unsafe extern "C" fn overwrite(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    _file_attributes: u32,
    _replace_attributes: u8,
    _allocation_size: u64,
    out: *mut FileInfo,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        let info = context.volume.overwrite(file_context as usize as u64)?;
        // SAFETY: `out` is a valid out pointer for one FileInfo.
        unsafe { give_info(info, out) }
    })
}

unsafe extern "C" fn write(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    buffer: *mut c_void,
    offset: u64,
    length: u32,
    to_end: u8,
    constrained: u8,
    transferred: *mut u32,
    out: *mut FileInfo,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        let data: &[u8] = if length == 0 {
            &[]
        } else {
            // SAFETY: `buffer` holds `length` initialized bytes for this call.
            unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), length as usize) }
        };
        let (written, info) = context.volume.write(
            file_context as usize as u64,
            offset,
            data,
            to_end != 0,
            constrained != 0,
        )?;
        let written = u32::try_from(written).map_err(|_| ntstatus(Errno::Io))?;
        // SAFETY: both are valid out pointers.
        unsafe {
            transferred.write(written);
            give_info(info, out)
        }
    })
}

unsafe extern "C" fn flush(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    out: *mut FileInfo,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        // A null context flushes the whole volume: nothing is held back for that.
        if file_context.is_null() {
            return Ok(());
        }
        let info = context.volume.flush(file_context as usize as u64)?;
        // SAFETY: `out` is a valid out pointer for one FileInfo.
        unsafe { give_info(info, out) }
    })
}

/// `FspCleanupDelete`.
const CLEANUP_DELETE: u32 = 0x1;

unsafe extern "C" fn cleanup(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    name: *mut u16,
    flags: u32,
) {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    // `Cleanup` returns nothing: a refused commit is recorded by the backend, which
    // keeps the content (D1109), and a delete was already allowed by `CanDelete`.
    run(context, |context| {
        let handle = file_context as usize as u64;
        if flags & CLEANUP_DELETE == 0 || name.is_null() {
            return context.volume.finish(handle);
        }
        // SAFETY: a non-null name is a NUL-terminated path valid for this call.
        context.volume.delete(handle, unsafe { units(name) })
    });
}

/// Times and attributes are not stored; the call succeeds so saving programs that set
/// them carry on (divergences.md).
unsafe extern "C" fn set_basic_info(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    _file_attributes: u32,
    _creation_time: u64,
    _last_access_time: u64,
    _last_write_time: u64,
    _change_time: u64,
    out: *mut FileInfo,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        let info = context.volume.info(file_context as usize as u64)?;
        // SAFETY: `out` is a valid out pointer for one FileInfo.
        unsafe { give_info(info, out) }
    })
}

unsafe extern "C" fn set_file_size(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    new_size: u64,
    allocation: u8,
    out: *mut FileInfo,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        let handle = file_context as usize as u64;
        let info = context.volume.set_size(handle, new_size, allocation != 0)?;
        // SAFETY: `out` is a valid out pointer for one FileInfo.
        unsafe { give_info(info, out) }
    })
}

/// Security is not stored. The call succeeds because `ReplaceFileW`, which editors save
/// with, copies the replaced file's ACL onto the new one (divergences.md).
unsafe extern "C" fn set_security(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    _security_information: u32,
    _descriptor: *mut c_void,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        match context
            .volume
            .may_change_open(file_context as usize as u64)?
        {
            true => Ok(()),
            false => Err(ntstatus(Errno::ReadOnly)),
        }
    })
}

// Without this one WinFsp reports a delete as done, though nothing is deleted.
unsafe extern "C" fn can_delete(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    _name: *mut u16,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        context.volume.can_delete(file_context as usize as u64)
    })
}

unsafe extern "C" fn rename(
    fs: *mut FileSystem,
    _file_context: *mut c_void,
    name: *mut u16,
    new_name: *mut u16,
    replace: u8,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        // SAFETY: WinFsp passes both as NUL-terminated paths valid for this call.
        let (from, to) = unsafe { (units(name), units(new_name)) };
        context.volume.rename(from, to, replace != 0)
    })
}

unsafe extern "C" fn close(fs: *mut FileSystem, file_context: *mut c_void) {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    // `Close` returns nothing, so the status is dropped.
    run(context, |context| {
        context.volume.close(file_context as usize as u64);
        Ok(())
    });
}

unsafe extern "C" fn read(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    buffer: *mut c_void,
    offset: u64,
    length: u32,
    transferred: *mut u32,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        let buffer: &mut [u8] = if length == 0 {
            &mut []
        } else {
            // SAFETY: `buffer` is writable for `length` bytes for this call and no
            // one else touches it meanwhile. It is zeroed so the slice is initialized.
            unsafe {
                buffer.cast::<u8>().write_bytes(0, length as usize);
                std::slice::from_raw_parts_mut(buffer.cast::<u8>(), length as usize)
            }
        };
        let read = context
            .volume
            .read(file_context as usize as u64, offset, buffer)?;
        let read = u32::try_from(read.min(buffer.len())).map_err(|_| ntstatus(Errno::Io))?;
        // SAFETY: `transferred` is a valid out pointer.
        unsafe { transferred.write(read) };
        Ok(())
    })
}

unsafe extern "C" fn get_file_info(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    out: *mut FileInfo,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        let info = context.volume.info(file_context as usize as u64)?;
        // SAFETY: `out` is a valid out pointer for one FileInfo.
        unsafe { out.write(info) };
        Ok(())
    })
}

unsafe extern "C" fn get_security(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    security: *mut c_void,
    security_size: *mut usize,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        let may_change = context
            .volume
            .may_change_open(file_context as usize as u64)?;
        // SAFETY: WinFsp passes `security_size` null or holding the capacity of
        // `security`.
        unsafe { give_security(context.security.of(may_change), security, security_size) }
    })
}

unsafe extern "C" fn read_directory(
    fs: *mut FileSystem,
    file_context: *mut c_void,
    _pattern: *mut u16,
    marker: *mut u16,
    buffer: *mut c_void,
    length: u32,
    transferred: *mut u32,
) -> Status {
    // SAFETY: WinFsp passes its own live file system, and `context` stays in this call.
    let context = unsafe { context(fs) };
    run(context, |context| {
        let marker = if marker.is_null() {
            None
        } else {
            // SAFETY: a non-null marker is a NUL-terminated name valid for this call.
            Some(unsafe { units(marker) })
        };
        let add = context.add_dir_info;
        // SAFETY: `entry` is a complete record of `entry.size` bytes; `buffer`,
        // `length` and `transferred` are the ones WinFsp passed, as the helper asks.
        let mut push = |entry: &DirInfo| unsafe { add(entry, buffer, length, transferred) != 0 };
        let done =
            context
                .volume
                .read_directory(file_context as usize as u64, marker, &mut push)?;
        if done {
            // SAFETY: a null record marks the end of the listing; the rest as above.
            unsafe { add(std::ptr::null(), buffer, length, transferred) };
        }
        Ok(())
    })
}

const READING: Interface = Interface {
    get_volume_info: Some(get_volume_info),
    get_security_by_name: Some(get_security_by_name),
    create: Some(create),
    open: Some(open),
    overwrite: Some(overwrite),
    close: Some(close),
    read: Some(read),
    get_file_info: Some(get_file_info),
    can_delete: Some(can_delete),
    get_security: Some(get_security),
    read_directory: Some(read_directory),
    ..Interface::EMPTY
};

static READ_ONLY: Interface = READING;

static READ_WRITE: Interface = Interface {
    cleanup: Some(cleanup),
    write: Some(write),
    flush: Some(flush),
    set_basic_info: Some(set_basic_info),
    set_file_size: Some(set_file_size),
    set_security: Some(set_security),
    rename: Some(rename),
    ..READING
};

fn volume_params(created: u64, read_only: bool) -> VolumeParams {
    // A read-only volume needs no `Cleanup`. A writable one needs every one: a new,
    // empty file is committed there, and WinFsp sends `Close` only later.
    let flags = match read_only {
        true => abi::FLAG_READ_ONLY_VOLUME | abi::FLAG_POST_CLEANUP_WHEN_MODIFIED_ONLY,
        false => 0,
    };
    let mut file_system_name = [0; 16];
    // Leaves the last unit zero as the terminator.
    for (slot, unit) in file_system_name[..15]
        .iter_mut()
        .zip(FILE_SYSTEM_NAME.encode_utf16())
    {
        *slot = unit;
    }
    VolumeParams {
        version: std::mem::size_of::<VolumeParams>() as u16,
        sector_size: 4096,
        sectors_per_allocation_unit: 1,
        max_component_length: rusty_fuse::NAME_MAX as u16,
        volume_creation_time: created,
        // Only tells volumes apart; the low bits of the creation time do.
        volume_serial_number: created as u32,
        transact_timeout: 0,
        irp_timeout: 0,
        irp_capacity: 0,
        // No kernel caching: the backend is asked every time.
        file_info_timeout: 0,
        flags: abi::FLAG_CASE_SENSITIVE_SEARCH
            | abi::FLAG_CASE_PRESERVED_NAMES
            | abi::FLAG_UNICODE_ON_DISK
            | abi::FLAG_PERSISTENT_ACLS
            | abi::FLAG_UM_FILE_CONTEXT_IS_USER_CONTEXT2
            | flags,
        prefix: [0; 192],
        file_system_name,
        timeout_flags: 0,
        volume_info_timeout: 0,
        dir_info_timeout: 0,
        security_timeout: 0,
        stream_info_timeout: 0,
        ea_timeout: 0,
        fsext_control_code: 0,
        reserved32: [0],
        reserved64: [0; 2],
    }
}

/// The exports a mount needs.
struct Api {
    create: ffi::FileSystemCreate,
    delete: ffi::FileSystemDelete,
    set_mount_point: ffi::SetMountPoint,
    start_dispatcher: ffi::StartDispatcher,
    stop_dispatcher: ffi::StopDispatcher,
    add_dir_info: ffi::AddDirInfo,
}

impl Api {
    fn resolve(driver: &Driver) -> Result<Self, MountError> {
        macro_rules! export {
            ($name:literal, $ty:ty) => {{
                let address = driver.export($name)?;
                // SAFETY: the address is the named export of the loaded WinFsp DLL, and
                // `$ty` is its signature from winfsp.h.
                unsafe { std::mem::transmute::<*mut c_void, $ty>(address) }
            }};
        }
        Ok(Self {
            create: export!("FspFileSystemCreate", ffi::FileSystemCreate),
            delete: export!("FspFileSystemDelete", ffi::FileSystemDelete),
            set_mount_point: export!("FspFileSystemSetMountPoint", ffi::SetMountPoint),
            start_dispatcher: export!("FspFileSystemStartDispatcher", ffi::StartDispatcher),
            stop_dispatcher: export!("FspFileSystemStopDispatcher", ffi::StopDispatcher),
            add_dir_info: export!("FspFileSystemAddDirInfo", ffi::AddDirInfo),
        })
    }
}

fn check(call: &'static str, status: Status) -> Result<(), MountError> {
    if status >= 0 {
        return Ok(());
    }
    Err(MountError::Winfsp {
        call,
        status: status as u32,
    })
}

/// A mounted filesystem. Dropping it unmounts, waits for running callbacks, releases
/// every open left on the backend and unloads the DLL.
pub struct Mount {
    file_system: *mut FileSystem,
    delete: ffi::FileSystemDelete,
    stop_dispatcher: ffi::StopDispatcher,
    dispatching: bool,
    context: Box<Context>,
    /// Last, so the DLL outlives the calls above.
    _driver: Driver,
}

impl Mount {
    /// The entries listings have left out so far (symlinks, names Windows cannot spell),
    /// at most 1000.
    #[must_use]
    pub fn skipped(&self) -> Vec<Skipped> {
        self.context.volume.skipped()
    }
}

impl std::fmt::Debug for Mount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mount").finish_non_exhaustive()
    }
}

impl Drop for Mount {
    fn drop(&mut self) {
        if self.dispatching {
            // SAFETY: the dispatcher was started on this live file system; the call
            // returns once no callback is running.
            unsafe { (self.stop_dispatcher)(self.file_system) };
        }
        // SAFETY: the file system came from `FspFileSystemCreate`, is deleted once, and
        // is not used after. Deleting also removes the mount point.
        unsafe { (self.delete)(self.file_system) };
        self.context.volume.close_all();
    }
}

/// Mounts `fs` read-only at `mount_point`: a free drive letter (`X:`) or a directory path
/// that does not exist yet, whose parent does.
///
/// # Errors
/// [`MountError::DriverMissing`] without WinFsp, [`MountError::InvalidMountPoint`] for an
/// empty path or one holding NUL, [`MountError::Winfsp`] when WinFsp refuses (for
/// example the mount point is taken).
pub fn mount_ro(fs: Arc<dyn Filesystem>, mount_point: &str) -> Result<Mount, MountError> {
    let security = security::Descriptors::read_only()?;
    mount(Volume::new(fs), security, &READ_ONLY, mount_point)
}

/// Mounts `fs` with changes at `mount_point`, as [`mount_ro`] otherwise. Only the user
/// running this process may write; everyone may read.
///
/// `Close` and `Cleanup` cannot report an error to the program that saved, so the
/// backend must keep what it cannot store.
///
/// # Errors
/// As [`mount_ro`].
pub fn mount_rw(fs: Arc<dyn Writable>, mount_point: &str) -> Result<Mount, MountError> {
    let security = security::Descriptors::owned_by_this_user()?;
    mount(Volume::writable(fs), security, &READ_WRITE, mount_point)
}

fn mount(
    volume: Volume,
    security: security::Descriptors,
    interface: &'static Interface,
    mount_point: &str,
) -> Result<Mount, MountError> {
    if mount_point.is_empty() || mount_point.contains('\0') {
        return Err(MountError::InvalidMountPoint);
    }
    let driver = Driver::load()?;
    let api = Api::resolve(&driver)?;
    let created = filetime(SystemTime::now());
    let context = Box::new(Context {
        volume,
        security,
        add_dir_info: api.add_dir_info,
        created,
    });
    let device = wide(DISK_DEVICE);
    let params = volume_params(context.created, !context.volume.takes_changes());
    let mut file_system = core::ptr::null_mut();
    // SAFETY: `device` is NUL-terminated, `params` and the static `interface` match the C
    // layouts, and `file_system` is a valid out pointer. `interface` lives forever, as
    // WinFsp keeps the pointer.
    let status = unsafe { (api.create)(device.as_ptr(), &params, interface, &mut file_system) };
    check("FspFileSystemCreate", status)?;
    let mut mount = Mount {
        file_system,
        delete: api.delete,
        stop_dispatcher: api.stop_dispatcher,
        dispatching: false,
        context,
        _driver: driver,
    };
    let user_context: *const Context = &*mount.context;
    // SAFETY: `file_system` was just created and nothing dispatches yet. The boxed
    // context does not move and is dropped only after the dispatcher has stopped.
    unsafe { (*mount.file_system).user_context = user_context.cast_mut().cast() };
    let point = wide(mount_point);
    // SAFETY: a live file system and a NUL-terminated path.
    let status = unsafe { (api.set_mount_point)(mount.file_system, point.as_ptr()) };
    check("FspFileSystemSetMountPoint", status)?;
    // SAFETY: a live file system with its context set; 0 picks the default thread count.
    let status = unsafe { (api.start_dispatcher)(mount.file_system, 0) };
    check("FspFileSystemStartDispatcher", status)?;
    mount.dispatching = true;
    Ok(mount)
}
