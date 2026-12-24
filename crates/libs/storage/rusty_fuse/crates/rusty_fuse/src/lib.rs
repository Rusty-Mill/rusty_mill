//! The rusty_fuse port: one inode-based `Filesystem` trait (the read core), a
//! `Writable` trait for backends that take writes, and the types they speak.
//!
//! A backend implements [`Filesystem`] once; an OS adapter (FUSE on Linux,
//! ProjFS on Windows, FSKit on macOS) translates kernel requests into calls on
//! it. This crate holds no adapter, makes no OS call and contains no `unsafe`
//! (design.md § Port, DECISIONS D6, D9).
//!
//! `Xattrs` is the optional capability for extended attributes (card #1945).
//!
//! `Writable` covers changing existing files only; creating, removing and
//! renaming arrive with the slices that need them, as do `Projected` and the
//! `mount_*` functions.

#![forbid(unsafe_code)]

mod errno;
mod name;
mod types;

pub use errno::Errno;
pub use name::{Name, NAME_MAX};
pub use types::{
    Attr, Cookie, DirEntry, DirSink, Entry, Handle, NodeId, NodeKind, OpenFlags, Ttl, Verifier,
};

/// The read core every backend implements.
///
/// Adapters call it concurrently from several threads, so implementations use
/// interior mutability. Node ids are stable for the life of a mount and the
/// root is [`NodeId::ROOT`]. `lookup` counts one reference on the returned
/// node; `forget` drops `nlookup` of them.
pub trait Filesystem: Send + Sync {
    /// Resolves `name` inside directory `parent`.
    ///
    /// # Errors
    /// `NoEnt` when the name does not exist, `NotDir` when `parent` is not a
    /// directory, `Stale` when `parent` is unknown.
    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno>;

    /// Returns the attributes of `id`.
    ///
    /// # Errors
    /// `Stale` when `id` is unknown, `NoEnt` when it has gone.
    fn getattr(&self, id: NodeId) -> Result<Attr, Errno>;

    /// How long an adapter may trust the attributes `getattr` returns for `id`.
    /// [`Entry::ttl`] does the same for a name and the attributes `lookup`
    /// returns. The default is [`Ttl::ZERO`]: every `stat` reaches the backend.
    /// A backend that raises it tells the adapter when something changed
    /// behind its back (the adapter's invalidation call), or serves stale
    /// answers for up to the TTL.
    fn attr_ttl(&self, id: NodeId) -> Ttl {
        let _ = id;
        Ttl::ZERO
    }

    /// Pushes the entries of `dir`, starting after `cookie`, into `sink` until
    /// the sink is full or the directory ends. `.` and `..` are not listed;
    /// adapters add them where their OS wants them.
    ///
    /// Returns the directory's current verifier. A caller resuming with a
    /// non-start cookie passes the verifier it was given; when the directory
    /// changed since, the call fails with `Stale` and the caller restarts.
    ///
    /// # Errors
    /// `NotDir`, `Stale` (unknown id or changed directory), `NoEnt`.
    fn readdir(
        &self,
        dir: NodeId,
        cookie: Cookie,
        verifier: Verifier,
        sink: &mut dyn DirSink,
    ) -> Result<Verifier, Errno>;

    /// Opens `id`. The default needs no per-open state.
    ///
    /// # Errors
    /// Backend-specific; a read-only backend refuses write access with `ReadOnly`.
    fn open(&self, id: NodeId, flags: OpenFlags) -> Result<Handle, Errno> {
        let _ = (id, flags);
        Ok(Handle::NONE)
    }

    /// Reads into `buf` from `offset`, returning the bytes read. Zero means
    /// end of file. A short read happens only at end of file.
    ///
    /// # Errors
    /// `IsDir`, `BadHandle`, `Stale`, `Io`.
    fn read(&self, id: NodeId, fh: Handle, offset: u64, buf: &mut [u8]) -> Result<usize, Errno>;

    /// Releases a handle returned by [`Filesystem::open`].
    fn release(&self, id: NodeId, fh: Handle) {
        let _ = (id, fh);
    }

    /// Writes the target of symlink `id` into `buf`, replacing its contents.
    ///
    /// # Errors
    /// `Inval` when `id` is not a symlink (the default).
    fn readlink(&self, id: NodeId, buf: &mut Vec<u8>) -> Result<(), Errno> {
        let _ = (id, buf);
        Err(Errno::Inval)
    }

    /// Drops `nlookup` references taken by [`Filesystem::lookup`].
    fn forget(&self, id: NodeId, nlookup: u64) {
        let _ = (id, nlookup);
    }
}

/// A backend that takes changes (design.md § Port).
///
/// The calls on a file name a handle from [`Filesystem::open`] with
/// [`OpenFlags::WRITE`], or from [`Writable::create`]. A method added here later has a default body, so
/// adding it breaks no backend.
pub trait Writable: Filesystem {
    /// Writes all of `data` at `offset`, extending the file with zeros if
    /// `offset` is past its end, and returns `data.len()`.
    ///
    /// # Errors
    /// `IsDir`, `BadHandle`, `Stale`, `ReadOnly`, `FileTooLarge`, `Io`.
    fn write(&self, id: NodeId, fh: Handle, offset: u64, data: &[u8]) -> Result<usize, Errno>;

    /// Truncates or zero-extends the file to `len` bytes.
    ///
    /// # Errors
    /// As [`Writable::write`].
    fn set_len(&self, id: NodeId, fh: Handle, len: u64) -> Result<(), Errno>;

    /// Makes the handle's changes permanent; may be called any number of
    /// times. This is the call that can report a refused save:
    /// [`Filesystem::release`] cannot, so an adapter flushes first wherever
    /// its OS lets it return the error.
    ///
    /// # Errors
    /// `Conflict` when the file changed elsewhere since it was opened, `Inval`
    /// when the backend cannot hold the content, `BadHandle`, `Io`.
    fn flush(&self, id: NodeId, fh: Handle) -> Result<(), Errno>;

    /// The program closed the file: commit, though the handle stays open and may
    /// still write until [`Filesystem::release`]. An adapter calls this where the
    /// platform separates the two (WinFsp's `Cleanup`), so that a refused change
    /// is dealt with at once. The default is [`Writable::flush`].
    ///
    /// # Errors
    /// As [`Writable::flush`].
    fn finish(&self, id: NodeId, fh: Handle) -> Result<(), Errno> {
        self.flush(id, fh)
    }

    /// The file's size as this handle sees it, which can differ from
    /// [`Filesystem::getattr`] while the file changes elsewhere.
    ///
    /// # Errors
    /// `BadHandle`, `Stale`.
    fn len(&self, id: NodeId, fh: Handle) -> Result<u64, Errno> {
        let _ = fh;
        Ok(self.getattr(id)?.size)
    }

    /// Creates the empty file `name` in `parent` and opens it for writing,
    /// taking one lookup reference as [`Filesystem::lookup`] does.
    ///
    /// # Errors
    /// `Exists`, `NotDir`, `ReadOnly`, `Inval`, `NotSupported` (the default),
    /// `Io`.
    fn create(&self, parent: NodeId, name: Name<'_>) -> Result<(Entry, Handle), Errno> {
        let _ = (parent, name);
        Err(Errno::NotSupported)
    }

    /// Makes the directory `name` in `parent`, taking one lookup reference.
    ///
    /// # Errors
    /// As [`Writable::create`].
    fn mkdir(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        let _ = (parent, name);
        Err(Errno::NotSupported)
    }

    /// Removes the file `name` from `parent`.
    ///
    /// # Errors
    /// `NoEnt`, `IsDir`, `ReadOnly`, `Conflict` (it changed meanwhile),
    /// `NotSupported` (the default), `Io`.
    fn unlink(&self, parent: NodeId, name: Name<'_>) -> Result<(), Errno> {
        let _ = (parent, name);
        Err(Errno::NotSupported)
    }

    /// Removes the empty directory `name` from `parent`.
    ///
    /// # Errors
    /// `NoEnt`, `NotDir`, `NotEmpty`, `ReadOnly`, `NotSupported` (the default),
    /// `Io`.
    fn rmdir(&self, parent: NodeId, name: Name<'_>) -> Result<(), Errno> {
        let _ = (parent, name);
        Err(Errno::NotSupported)
    }

    /// Renames or moves `name` in `parent` to `new_name` in `new_parent`. With
    /// `replace`, a file already there is replaced; a directory never is. The
    /// node keeps its id and its open handles.
    ///
    /// # Errors
    /// `NoEnt`, `Exists`, `IsDir`, `NotDir`, `Inval` (a directory into itself),
    /// `ReadOnly`, `Conflict`, `NotSupported` (the default), `Io`.
    fn rename(
        &self,
        parent: NodeId,
        name: Name<'_>,
        new_parent: NodeId,
        new_name: Name<'_>,
        replace: bool,
    ) -> Result<(), Errno> {
        let _ = (parent, name, new_parent, new_name, replace);
        Err(Errno::NotSupported)
    }
}

/// How [`Xattrs::set`] treats an attribute that already exists (`setxattr(2)` flags).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetMode {
    /// Create or replace.
    Any,
    /// Fail with `Exists` if the attribute is there (`XATTR_CREATE`).
    Create,
    /// Fail with `NoAttr` if it is not there (`XATTR_REPLACE`).
    Replace,
}

/// Optional capability: extended attributes (name to bytes) on nodes. An adapter
/// serves it only where the OS has the concept (FUSE); others leave it unsupported
/// (divergences.md). Names are raw bytes, non-empty and at most [`NAME_MAX`] long.
pub trait Xattrs: Filesystem {
    /// The value of attribute `name` on `id`.
    ///
    /// # Errors
    /// `NoAttr`, `Stale`, `Inval` (empty or oversized name), `Io`.
    fn get_xattr(&self, id: NodeId, name: &[u8]) -> Result<Vec<u8>, Errno>;

    /// Sets attribute `name` to `value` as `mode` says.
    ///
    /// # Errors
    /// `Exists` (`Create`), `NoAttr` (`Replace`), `FileTooLarge` (value over the
    /// backend's limit), `ReadOnly`, `Stale`, `Inval`, `Io`.
    fn set_xattr(&self, id: NodeId, name: &[u8], value: &[u8], mode: SetMode) -> Result<(), Errno>;

    /// The names of all attributes on `id`, in a stable order.
    ///
    /// # Errors
    /// `Stale`, `Io`.
    fn list_xattrs(&self, id: NodeId) -> Result<Vec<Vec<u8>>, Errno>;

    /// Removes attribute `name` from `id`.
    ///
    /// # Errors
    /// `NoAttr`, `ReadOnly`, `Stale`, `Inval`, `Io`.
    fn remove_xattr(&self, id: NodeId, name: &[u8]) -> Result<(), Errno>;
}
