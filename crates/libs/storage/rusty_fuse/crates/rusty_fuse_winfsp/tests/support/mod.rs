//! Helpers for the mount tests: mounting in a temp directory, raw Win32 calls that keep
//! their status codes, and a backend that fails on request.

// Test-only FFI; each block says why it is sound.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use rusty_fuse::{
    Attr, Cookie, DirSink, Entry, Errno, Filesystem, Handle, Name, NodeId, OpenFlags, Ttl,
    Verifier, Writable,
};
use rusty_fuse_conformance::{fixture, FixtureItem, MemFs};
use rusty_fuse_winfsp::{mount_ro, mount_rw, probe, Mount, MountError, Skipped};

pub const FILE_CASE_SENSITIVE_SEARCH: u32 = 0x0000_0001;
pub const FILE_READ_ONLY_VOLUME: u32 = 0x0008_0000;

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const DELETE: u32 = 0x0001_0000;
const FILE_APPEND_DATA: u32 = 0x0004;
const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
const SHARE_ALL: u32 = 7;
const CREATE_NEW: u32 = 1;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const TRUNCATE_EXISTING: u32 = 5;
const FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
const FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const MOVEFILE_REPLACE_EXISTING: u32 = 1;
const INVALID_HANDLE: isize = -1;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        disposition: u32,
        flags: u32,
        template: isize,
    ) -> isize;
    fn CloseHandle(handle: isize) -> i32;
    fn ReadFile(
        file: isize,
        buffer: *mut u8,
        length: u32,
        read: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn SetFilePointerEx(file: isize, distance: i64, new: *mut i64, method: u32) -> i32;
    fn DeleteFileW(name: *const u16) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn CreateDirectoryW(name: *const u16, security: *const c_void) -> i32;
    fn RemoveDirectoryW(name: *const u16) -> i32;
    fn SetFileAttributesW(name: *const u16, attributes: u32) -> i32;
    fn GetLastError() -> u32;
    fn GetLogicalDrives() -> u32;
    fn GetVolumeInformationW(
        root: *const u16,
        label: *mut u16,
        label_len: u32,
        serial: *mut u32,
        max_component: *mut u32,
        flags: *mut u32,
        file_system: *mut u16,
        file_system_len: u32,
    ) -> i32;
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn RtlGetLastNtStatus() -> i32;
}

/// What one call returned. Zero in both fields is success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub status: u32,
    pub win32: u32,
}

impl Outcome {
    const SUCCESS: Self = Self {
        status: 0,
        win32: 0,
    };

    fn last() -> Self {
        // SAFETY: both only read the calling thread's last-error slots, set by the call
        // that just failed.
        let (status, win32) = unsafe { (RtlGetLastNtStatus(), GetLastError()) };
        Self {
            status: status as u32,
            win32,
        }
    }

    fn from_bool(ok: i32) -> Self {
        if ok != 0 {
            Self::SUCCESS
        } else {
            Self::last()
        }
    }

    pub fn is_success(self) -> bool {
        self == Self::SUCCESS
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_success() {
            return f.write_str("success");
        }
        write!(f, "{:#010x} / {}", self.status, self.win32)
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.to_str()
        .expect("test paths are UTF-8")
        .encode_utf16()
        .chain([0])
        .collect()
}

/// An open Win32 handle, closed on drop.
struct File(isize);

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: the handle is open and owned by this value.
        unsafe { CloseHandle(self.0) };
    }
}

fn create(path: &Path, access: u32, disposition: u32, flags: u32) -> Result<File, Outcome> {
    let name = wide(path);
    // SAFETY: `name` is NUL-terminated; the security and template arguments may be null.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            access,
            SHARE_ALL,
            std::ptr::null(),
            disposition,
            flags,
            0,
        )
    };
    if handle == INVALID_HANDLE {
        return Err(Outcome::last());
    }
    Ok(File(handle))
}

fn attempt(path: &Path, access: u32, disposition: u32, flags: u32) -> Outcome {
    create(path, access, disposition, flags).map_or_else(|e| e, |_| Outcome::SUCCESS)
}

pub fn open_read(path: &Path) -> Outcome {
    attempt(path, GENERIC_READ, OPEN_EXISTING, 0)
}

fn read_handle(file: &File, length: usize) -> Result<Vec<u8>, Outcome> {
    let mut buf = vec![0; length];
    let mut read = 0;
    // SAFETY: `buf` holds `length` bytes and `read` is a valid out pointer.
    let ok = unsafe {
        ReadFile(
            file.0,
            buf.as_mut_ptr(),
            u32::try_from(length).expect("small read"),
            &mut read,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(Outcome::last());
    }
    buf.truncate(read as usize);
    Ok(buf)
}

/// One `ReadFile` of up to `length` bytes at `offset`.
pub fn read_at(path: &Path, offset: i64, length: usize) -> Result<Vec<u8>, Outcome> {
    let file = create(path, GENERIC_READ, OPEN_EXISTING, 0)?;
    // SAFETY: the handle is open; a null new-position pointer is allowed.
    if unsafe { SetFilePointerEx(file.0, offset, std::ptr::null_mut(), 0) } == 0 {
        return Err(Outcome::last());
    }
    read_handle(&file, length)
}

fn delete(path: &Path) -> Outcome {
    let name = wide(path);
    // SAFETY: a NUL-terminated path.
    Outcome::from_bool(unsafe { DeleteFileW(name.as_ptr()) })
}

fn rename(from: &Path, to: &Path, flags: u32) -> Outcome {
    let (from, to) = (wide(from), wide(to));
    // SAFETY: two NUL-terminated paths.
    Outcome::from_bool(unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) })
}

fn make_dir(path: &Path) -> Outcome {
    let name = wide(path);
    // SAFETY: a NUL-terminated path; default security.
    Outcome::from_bool(unsafe { CreateDirectoryW(name.as_ptr(), std::ptr::null()) })
}

fn remove_dir(path: &Path) -> Outcome {
    let name = wide(path);
    // SAFETY: a NUL-terminated path.
    Outcome::from_bool(unsafe { RemoveDirectoryW(name.as_ptr()) })
}

fn set_attributes(path: &Path) -> Outcome {
    let name = wide(path);
    // SAFETY: a NUL-terminated path; 2 is FILE_ATTRIBUTE_HIDDEN.
    Outcome::from_bool(unsafe { SetFileAttributesW(name.as_ptr(), 2) })
}

/// Every way of changing something, tried under `root`.
pub fn changes(root: &Path) -> Vec<(&'static str, Outcome)> {
    let file = root.join("hello.txt");
    let other = root.join("dir\\a.txt");
    let empty = root.join("dir\\empty");
    let new = root.join("new.txt");
    let existing = |access| attempt(&file, access, OPEN_EXISTING, 0);
    vec![
        ("open for write", existing(GENERIC_WRITE)),
        ("open for append", existing(FILE_APPEND_DATA)),
        ("open for delete", existing(DELETE)),
        ("open for write-attributes", existing(FILE_WRITE_ATTRIBUTES)),
        (
            "create new file",
            attempt(&new, GENERIC_WRITE, CREATE_NEW, 0),
        ),
        (
            "create new file, read access",
            attempt(&new, GENERIC_READ, CREATE_NEW, 0),
        ),
        (
            "overwrite (CREATE_ALWAYS)",
            attempt(&file, GENERIC_WRITE, CREATE_ALWAYS, 0),
        ),
        (
            "truncate",
            attempt(&file, GENERIC_WRITE, TRUNCATE_EXISTING, 0),
        ),
        (
            "delete on close",
            attempt(&file, GENERIC_READ, OPEN_EXISTING, FLAG_DELETE_ON_CLOSE),
        ),
        ("delete file", delete(&file)),
        ("remove empty directory", remove_dir(&empty)),
        ("create directory", make_dir(&root.join("new-dir"))),
        ("rename", rename(&file, &new, 0)),
        (
            "rename over a file",
            rename(&file, &other, MOVEFILE_REPLACE_EXISTING),
        ),
        ("rename a directory", rename(&empty, &root.join("moved"), 0)),
        ("set attributes", set_attributes(&file)),
    ]
}

/// Failing calls whose codes come from where the path goes wrong, not from a change.
pub fn path_errors(root: &Path) -> Vec<(&'static str, Outcome)> {
    let open = |rest: &str| open_read(&root.join(rest));
    let dir = |rest: &str| {
        attempt(
            &root.join(rest),
            GENERIC_READ,
            OPEN_EXISTING,
            FLAG_BACKUP_SEMANTICS,
        )
    };
    let listing = match std::fs::read_dir(root.join("hello.txt")) {
        Ok(_) => Outcome::SUCCESS,
        Err(_) => Outcome::last(),
    };
    let read_directory = match create(
        &root.join("dir"),
        GENERIC_READ,
        OPEN_EXISTING,
        FLAG_BACKUP_SEMANTICS,
    ) {
        Ok(handle) => read_handle(&handle, 8).map_or_else(|e| e, |_| Outcome::SUCCESS),
        Err(e) => e,
    };
    vec![
        ("open a missing file", open("missing")),
        ("open under a missing directory", open("missing\\x")),
        ("open under a file", open("hello.txt\\x")),
        ("list a file", listing),
        ("open a directory as a file", open("dir")),
        ("read a directory handle", read_directory),
        ("open a file with a trailing backslash", open("hello.txt\\")),
        ("open a name with '<'", open("a<b")),
        ("open a 256-unit name", open(&"n".repeat(256))),
        ("open in another case", open("HELLO.TXT")),
        ("open a directory", dir("dir")),
        ("delete a missing file", delete(&root.join("missing"))),
        (
            "remove a missing directory",
            remove_dir(&root.join("missing")),
        ),
    ]
}

/// The names in `dir`, sorted.
pub fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display()))
        .map(|entry| {
            let entry = entry.expect("directory entry");
            entry.file_name().to_string_lossy().into_owned()
        })
        .collect();
    names.sort();
    names
}

#[derive(Debug)]
pub struct VolumeInformation {
    pub label: String,
    pub file_system: String,
    pub max_component: u32,
    pub flags: u32,
}

pub fn volume_information(root: &Path) -> VolumeInformation {
    let mut path = wide(root);
    path.pop();
    if path.last() != Some(&u16::from(b'\\')) {
        path.push(u16::from(b'\\'));
    }
    path.push(0);
    let (mut label, mut file_system) = ([0u16; 64], [0u16; 64]);
    let (mut serial, mut max_component, mut flags) = (0, 0, 0);
    // SAFETY: `path` is NUL-terminated with a trailing backslash; the buffers are as long
    // as the lengths passed and the other pointers are valid.
    let ok = unsafe {
        GetVolumeInformationW(
            path.as_ptr(),
            label.as_mut_ptr(),
            64,
            &mut serial,
            &mut max_component,
            &mut flags,
            file_system.as_mut_ptr(),
            64,
        )
    };
    assert!(ok != 0, "GetVolumeInformationW: {}", Outcome::last());
    let text = |units: &[u16]| {
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end])
    };
    VolumeInformation {
        label: text(&label),
        file_system: text(&file_system),
        max_component,
        flags,
    }
}

/// `true`, with a note, when the WinFsp DLL is not installed.
pub fn skip() -> bool {
    match probe() {
        Ok(()) => false,
        Err(e @ MountError::DriverMissing { .. }) => {
            println!("SKIPPED: {e}");
            true
        }
        Err(e) => panic!("probe: {e}"),
    }
}

/// A fresh directory under the temp directory.
fn scratch(tag: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "rusty_fuse_winfsp-{}-{tag}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create scratch directory");
    dir
}

/// A backend mounted on a directory, unmounted and cleaned up on drop.
pub struct Mounted {
    mount: Option<Mount>,
    dir: PathBuf,
}

impl Mounted {
    /// `None` when WinFsp is absent.
    pub fn new(tag: &str, fs: Arc<dyn Filesystem>) -> Option<Self> {
        Self::with(tag, |point| mount_ro(fs, point))
    }

    /// As [`Mounted::new`], taking changes.
    #[allow(dead_code)]
    pub fn writable(tag: &str, fs: Arc<dyn Writable>) -> Option<Self> {
        Self::with(tag, |point| mount_rw(fs, point))
    }

    fn with(tag: &str, mount: impl FnOnce(&str) -> Result<Mount, MountError>) -> Option<Self> {
        if skip() {
            return None;
        }
        let dir = scratch(tag);
        let point = dir.join("mnt");
        let mount = mount(point.to_str().expect("utf-8 temp dir"))
            .unwrap_or_else(|e| panic!("mount {}: {e}", point.display()));
        println!("mounted at {}", point.display());
        Some(Self {
            mount: Some(mount),
            dir,
        })
    }

    pub fn fixture(tag: &str) -> Option<Self> {
        Self::new(tag, Arc::new(MemFs::with_fixture().expect("fixture loads")))
    }

    pub fn skipped(&self) -> Vec<Skipped> {
        self.mount.as_ref().map(Mount::skipped).unwrap_or_default()
    }

    pub fn path(&self, rest: &str) -> PathBuf {
        let point = self.dir.join("mnt");
        if rest.is_empty() {
            point
        } else {
            point.join(rest)
        }
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        drop(self.mount.take());
        // Not recursive below the mount point: it is gone once unmounted.
        let _ = std::fs::remove_dir(&self.dir);
    }
}

/// The fixture as real files on the temp volume, to compare status codes with NTFS.
pub struct NtfsFixture {
    dir: PathBuf,
}

impl NtfsFixture {
    pub fn new(tag: &str) -> Self {
        let dir = scratch(tag);
        for item in fixture() {
            match item {
                FixtureItem::Dir(path) => {
                    std::fs::create_dir(dir.join(path.replace('/', "\\"))).expect("mkdir");
                }
                FixtureItem::File(path, data) => {
                    std::fs::write(dir.join(path.replace('/', "\\")), data).expect("write");
                }
            }
        }
        Self { dir }
    }

    pub fn root(&self) -> PathBuf {
        self.dir.clone()
    }
}

impl Drop for NtfsFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A drive letter nothing uses, as `X:`, searched from `Z:` down.
pub fn free_drive_letter() -> String {
    // SAFETY: no arguments; returns a bit mask of the drives in use.
    let used = unsafe { GetLogicalDrives() };
    let letter = (b'D'..=b'Z')
        .rev()
        .find(|c| used & (1 << (c - b'A')) == 0)
        .expect("a free drive letter");
    format!("{}:", char::from(letter))
}

pub fn add_file(fs: &MemFs, parent: NodeId, name: &str, data: &[u8]) {
    let name = Name::try_from(name).expect("valid name");
    fs.add_file(parent, name, data.to_vec()).expect("add file");
}

pub const ALL_ERRNOS: [Errno; 12] = [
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
    Errno::Io,
];

/// `memfs` with one file per error and call: `lookup-3` fails `lookup` with
/// `ALL_ERRNOS[3]`, `open-3` fails `open`, `read-3` fails `read`.
pub struct Faulty {
    inner: MemFs,
    faults: Vec<(NodeId, &'static str, Errno)>,
    /// The file whose `read` panics.
    panics: NodeId,
}

impl Faulty {
    pub fn new() -> Self {
        let inner = MemFs::new();
        let mut faults = Vec::new();
        for (i, errno) in ALL_ERRNOS.into_iter().enumerate() {
            for site in ["open", "read"] {
                let name = format!("{site}-{i}");
                let name = Name::try_from(name.as_str()).expect("valid name");
                let id = inner
                    .add_file(NodeId::ROOT, name, b"data".to_vec())
                    .expect("add file");
                faults.push((id, site, errno));
            }
        }
        let name = Name::try_from("panic").expect("valid name");
        let panics = inner
            .add_file(NodeId::ROOT, name, b"data".to_vec())
            .expect("add file");
        Self {
            inner,
            faults,
            panics,
        }
    }

    fn check(&self, id: NodeId, site: &str) -> Result<(), Errno> {
        match self.faults.iter().find(|f| f.0 == id && f.1 == site) {
            Some(&(_, _, errno)) => Err(errno),
            None => Ok(()),
        }
    }
}

impl Filesystem for Faulty {
    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        if let Some(i) = name.as_bytes().strip_prefix(b"lookup-") {
            let i: usize = String::from_utf8_lossy(i).parse().map_err(|_| Errno::Io)?;
            return Err(ALL_ERRNOS[i]);
        }
        let entry = self.inner.lookup(parent, name)?;
        Ok(Entry {
            ttl: Ttl::ZERO,
            ..entry
        })
    }

    fn getattr(&self, id: NodeId) -> Result<Attr, Errno> {
        self.inner.getattr(id)
    }

    fn readdir(
        &self,
        dir: NodeId,
        cookie: Cookie,
        verifier: Verifier,
        sink: &mut dyn DirSink,
    ) -> Result<Verifier, Errno> {
        self.inner.readdir(dir, cookie, verifier, sink)
    }

    fn open(&self, id: NodeId, flags: OpenFlags) -> Result<Handle, Errno> {
        self.check(id, "open")?;
        self.inner.open(id, flags)
    }

    fn read(&self, id: NodeId, fh: Handle, offset: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        assert!(id != self.panics, "deliberate backend panic");
        self.check(id, "read")?;
        self.inner.read(id, fh, offset, buf)
    }
}

/// Runs the call that reaches `site` on the file that fails there with `errno`.
pub fn fault(root: &Path, site: &str, errno: Errno) -> Outcome {
    let index = ALL_ERRNOS.iter().position(|&e| e == errno).expect("listed");
    let path = root.join(format!("{site}-{index}"));
    match site {
        "read" => read_at(&path, 0, 4).map_or_else(|e| e, |_| Outcome::SUCCESS),
        _ => open_read(&path),
    }
}
