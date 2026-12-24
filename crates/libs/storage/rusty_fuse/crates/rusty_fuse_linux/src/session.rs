//! The request loop: reads kernel requests from `/dev/fuse` and answers them
//! from a [`Filesystem`].

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{IoSlice, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rusty_fuse::{
    Cookie, DirEntry, DirSink, Errno, Filesystem, Handle, Name, NodeId, OpenFlags, SetMode,
    Verifier, Writable, Xattrs,
};

use crate::proto::{self, DirBuf, Header, Request};

const EINTR: i32 = 4;
const ENOENT: i32 = 2;
const ENODEV: i32 = 19;
const EINVAL: i32 = 22;
const ENOSYS: i32 = 38;
const EPROTO: i32 = 71;
const ERANGE: i32 = 34;
const XATTR_CREATE: u32 = 1;
const XATTR_REPLACE: u32 = 2;
const O_ACCMODE: u32 = 3;
const RENAME_NOREPLACE: u32 = 1;

/// The Linux errno for a port error.
#[must_use]
pub fn errno(e: Errno) -> i32 {
    match e {
        Errno::NoEnt => 2,
        Errno::Io => 5,
        Errno::BadHandle => 9,
        Errno::Access => 13,
        Errno::Exists => 17,
        Errno::NotDir => 20,
        Errno::IsDir => 21,
        Errno::Inval => 22,
        Errno::FileTooLarge => 27,
        Errno::ReadOnly => 30,
        Errno::NameTooLong => 36,
        Errno::NotEmpty => 39,
        Errno::Stale => 116,
        Errno::NoAttr => 61,
        Errno::NotSupported => 95,
        Errno::Conflict => 16,
        // Perm, and any error added to the port later.
        _ => 1,
    }
}

/// Offsets 1 and 2 are `.` and `..`; the backend's cookies follow.
const DOTS: u64 = 2;

/// The state one mount shares between its worker threads.
pub struct Session {
    fs: Arc<dyn Filesystem>,
    /// The same backend, when the mount takes changes.
    writer: Option<Arc<dyn Writable>>,
    /// The same backend, when it serves extended attributes; otherwise those opcodes are `ENOSYS`.
    xattrs: Option<Arc<dyn Xattrs>>,
    /// Open directories: handle to the verifier the backend last returned.
    dirs: Mutex<HashMap<u64, Verifier>>,
    /// File handles opened for writing: only these are committed or sized by handle.
    writing: Mutex<HashSet<u64>>,
    next_dir: AtomicU64,
}

/// What a worker does after a request.
enum Step {
    Reply(Result<Vec<u8>, i32>),
    NoReply,
    End(Vec<u8>),
}

impl Session {
    /// A session that refuses every change.
    #[must_use]
    pub fn read_only<F: Filesystem + 'static>(fs: Arc<F>) -> Self {
        Self::with(fs, None)
    }

    /// A session that passes changes to `fs`.
    #[must_use]
    pub fn writable<W: Writable + 'static>(fs: Arc<W>) -> Self {
        Self::with(fs.clone(), Some(fs))
    }

    fn with(fs: Arc<dyn Filesystem>, writer: Option<Arc<dyn Writable>>) -> Self {
        Self {
            fs,
            writer,
            xattrs: None,
            dirs: Mutex::new(HashMap::new()),
            writing: Mutex::new(HashSet::new()),
            next_dir: AtomicU64::new(1),
        }
    }

    /// Also serves extended attributes from `fs`, which must be the same backend.
    #[must_use]
    pub fn with_xattrs<X: Xattrs + 'static>(mut self, fs: Arc<X>) -> Self {
        self.xattrs = Some(fs);
        self
    }

    /// Serves requests from `dev` until the kernel ends the mount.
    ///
    /// # Errors
    /// The I/O error that stopped the loop; a normal unmount is `Ok`.
    pub fn run(&self, dev: &File) -> std::io::Result<()> {
        let mut buf = vec![0u8; proto::MAX_WRITE as usize + 4096];
        loop {
            let n = match (&*dev).read(&mut buf) {
                Ok(n) => n,
                Err(e) => match e.raw_os_error() {
                    Some(EINTR | ENOENT) => continue, // interrupted, or the request was withdrawn
                    Some(ENODEV) => return Ok(()),
                    _ => return Err(e),
                },
            };
            let request = &buf[..n];
            let Some(header) = proto::header(request) else {
                continue; // cannot even be answered: no trustworthy `unique`
            };
            let step = match proto::parse(header, &request[proto::IN_HEADER..]) {
                Some(r) => self.handle(header, r),
                None => Step::Reply(Err(EINVAL)),
            };
            let (result, last) = match step {
                Step::NoReply => continue,
                Step::Reply(r) => (r, false),
                Step::End(body) => (Ok(body), true),
            };
            send(dev, header.unique, result)?;
            if last {
                return Ok(());
            }
        }
    }

    fn handle(&self, h: Header, request: Request<'_>) -> Step {
        let reply = |r: Result<Vec<u8>, Errno>| Step::Reply(r.map_err(errno));
        let node = || NodeId::new(h.nodeid).ok_or(Errno::Stale);
        match request {
            Request::Init {
                major,
                minor,
                max_readahead,
            } => {
                if major != 7 || minor < proto::MIN_MINOR {
                    return Step::Reply(Err(EPROTO));
                }
                let body = proto::init_out(minor.min(proto::MINOR), max_readahead);
                Step::Reply(Ok(body))
            }
            Request::Destroy => Step::End(Vec::new()),
            Request::Interrupt => Step::NoReply,
            Request::Forget { nlookup } => {
                self.forget(h.nodeid, nlookup);
                Step::NoReply
            }
            Request::BatchForget(list) => {
                list.into_iter().for_each(|(id, n)| self.forget(id, n));
                Step::NoReply
            }
            Request::Lookup { name } => reply((|| {
                let entry = self.fs.lookup(node()?, Name::new(name)?)?;
                Ok(proto::entry_out(&entry))
            })()),
            Request::GetAttr { fh } => reply((|| {
                let id = node()?;
                let attr = self.attr_of(id, fh.map(Handle))?;
                Ok(proto::attr_out(id.get(), &attr, rusty_fuse::Ttl::ZERO))
            })()),
            Request::Write { fh, offset, data } => reply((|| {
                let n = self.writer()?.write(node()?, Handle(fh), offset, data)?;
                Ok(proto::write_out(n))
            })()),
            Request::SetAttr { size, fh } => reply((|| {
                let id = node()?;
                if let Some(len) = size {
                    self.truncate(id, fh.map(Handle), len)?;
                }
                // Mode, owner and times are not kept by the store: accepted, not applied.
                let attr = self.attr_of(id, fh.map(Handle))?;
                Ok(proto::attr_out(id.get(), &attr, rusty_fuse::Ttl::ZERO))
            })()),
            // `close(2)` of one descriptor: commit, and tell that program if it is refused.
            Request::Flush { fh } => reply(self.commit(node(), fh, true)),
            Request::Fsync { fh } => reply(self.commit(node(), fh, false)),
            Request::Create { flags: _, name } => reply((|| {
                let (entry, fh) = self.writer()?.create(node()?, Name::new(name)?)?;
                self.mark_writing(fh)?;
                Ok(proto::create_out(&entry, fh.0))
            })()),
            Request::Mkdir { name } => reply((|| {
                let entry = self.writer()?.mkdir(node()?, Name::new(name)?)?;
                Ok(proto::entry_out(&entry))
            })()),
            Request::Unlink { name } => reply((|| {
                self.writer()?.unlink(node()?, Name::new(name)?)?;
                Ok(Vec::new())
            })()),
            Request::Rmdir { name } => reply((|| {
                self.writer()?.rmdir(node()?, Name::new(name)?)?;
                Ok(Vec::new())
            })()),
            Request::Rename {
                newdir,
                flags,
                name,
                new_name,
            } => reply((|| {
                // RENAME_NOREPLACE keeps what is there; RENAME_EXCHANGE and the rest are not offered.
                if flags & !RENAME_NOREPLACE != 0 {
                    return Err(Errno::Inval);
                }
                let new_parent = NodeId::new(newdir).ok_or(Errno::Stale)?;
                let (from, to) = (Name::new(name)?, Name::new(new_name)?);
                let replace = flags & RENAME_NOREPLACE == 0;
                self.writer()?
                    .rename(node()?, from, new_parent, to, replace)?;
                Ok(Vec::new())
            })()),
            Request::OpenDir => reply((|| {
                node().and_then(|id| match self.fs.getattr(id)?.kind {
                    rusty_fuse::NodeKind::Dir => Ok(()),
                    _ => Err(Errno::NotDir),
                })?;
                let fh = self.next_dir.fetch_add(1, Ordering::Relaxed);
                self.dirs
                    .lock()
                    .map_err(|_| Errno::Io)?
                    .insert(fh, Verifier::NONE);
                Ok(proto::open_out(fh))
            })()),
            Request::ReadDir { fh, offset, size } => reply(self.readdir(node(), fh, offset, size)),
            Request::ReleaseDir { fh } => {
                if let Ok(mut dirs) = self.dirs.lock() {
                    dirs.remove(&fh);
                }
                Step::Reply(Ok(Vec::new()))
            }
            Request::Open { flags } => reply((|| {
                let write = flags & O_ACCMODE != 0;
                let fh = self.fs.open(node()?, OpenFlags { write })?;
                if write {
                    self.mark_writing(fh)?;
                }
                Ok(proto::open_out(fh.0))
            })()),
            Request::Read { fh, offset, size } => reply((|| {
                let mut data = vec![0u8; size.min(proto::MAX_WRITE) as usize];
                let n = self.fs.read(node()?, Handle(fh), offset, &mut data)?;
                data.truncate(n);
                Ok(data)
            })()),
            Request::Release { fh } => {
                if let Ok(mut writing) = self.writing.lock() {
                    writing.remove(&fh);
                }
                if let Some(id) = NodeId::new(h.nodeid) {
                    self.fs.release(id, Handle(fh));
                }
                Step::Reply(Ok(Vec::new()))
            }
            Request::ReadLink => reply((|| {
                let mut target = Vec::new();
                self.fs.readlink(node()?, &mut target)?;
                Ok(target)
            })()),
            Request::StatFs => Step::Reply(Ok(proto::statfs_out())),
            Request::SetXattr { .. }
            | Request::GetXattr { .. }
            | Request::ListXattr { .. }
            | Request::RemoveXattr { .. } => match &self.xattrs {
                Some(x) => {
                    Step::Reply(Self::xattr(&**x, h.nodeid, &request, self.writer.is_some()))
                }
                None => Step::Reply(Err(ENOSYS)),
            },
            Request::Other(_) => Step::Reply(Err(ENOSYS)),
        }
    }

    /// One extended-attribute request. A change on a read-only session is `EROFS`.
    fn xattr(
        x: &dyn Xattrs,
        nodeid: u64,
        request: &Request<'_>,
        writable: bool,
    ) -> Result<Vec<u8>, i32> {
        let id = NodeId::new(nodeid).ok_or(errno(Errno::Stale))?;
        // A size-0 query asks for the length; a buffer too small is `ERANGE`.
        let sized = |data: Vec<u8>, size: u32| match size {
            0 => Ok(proto::xattr_size_out(data.len())),
            n if data.len() > n as usize => Err(ERANGE),
            _ => Ok(data),
        };
        match *request {
            Request::GetXattr { size, name } => sized(x.get_xattr(id, name).map_err(errno)?, size),
            Request::ListXattr { size } => {
                let names = x.list_xattrs(id).map_err(errno)?;
                sized(
                    names
                        .into_iter()
                        .flat_map(|n| n.into_iter().chain([0]))
                        .collect(),
                    size,
                )
            }
            _ if !writable => Err(errno(Errno::ReadOnly)),
            Request::SetXattr { flags, name, value } => {
                // Unknown bits are refused, not masked off into a valid request.
                let mode = match flags {
                    XATTR_CREATE => SetMode::Create,
                    XATTR_REPLACE => SetMode::Replace,
                    0 => SetMode::Any,
                    _ => return Err(EINVAL),
                };
                x.set_xattr(id, name, value, mode)
                    .map(|()| Vec::new())
                    .map_err(errno)
            }
            Request::RemoveXattr { name } => {
                x.remove_xattr(id, name).map(|()| Vec::new()).map_err(errno)
            }
            _ => Err(EINVAL),
        }
    }

    fn mark_writing(&self, fh: Handle) -> Result<(), Errno> {
        self.writing.lock().map_err(|_| Errno::Io)?.insert(fh.0);
        Ok(())
    }

    fn is_writing(&self, fh: Handle) -> bool {
        self.writing.lock().is_ok_and(|w| w.contains(&fh.0))
    }

    fn writer(&self) -> Result<&Arc<dyn Writable>, Errno> {
        self.writer.as_ref().ok_or(Errno::ReadOnly)
    }

    /// Attributes, with the size this handle sees when the call came with one.
    fn attr_of(&self, id: NodeId, fh: Option<Handle>) -> Result<rusty_fuse::Attr, Errno> {
        let mut attr = self.fs.getattr(id)?;
        if let (Some(fh), Some(w)) = (fh.filter(|&h| self.is_writing(h)), &self.writer) {
            attr.size = w.len(id, fh)?;
        }
        Ok(attr)
    }

    /// Sets the length through the handle the call came with, or through a short-lived one.
    fn truncate(&self, id: NodeId, fh: Option<Handle>, len: u64) -> Result<(), Errno> {
        let w = self.writer()?;
        if let Some(fh) = fh.filter(|&h| self.is_writing(h)) {
            return w.set_len(id, fh, len);
        }
        let fh = w.open(id, OpenFlags::WRITE)?;
        let done = w.set_len(id, fh, len).and_then(|()| w.finish(id, fh));
        w.release(id, fh);
        done
    }

    fn commit(&self, id: Result<NodeId, Errno>, fh: u64, close: bool) -> Result<Vec<u8>, Errno> {
        let (w, id) = (self.writer.as_ref(), id?);
        // Nothing to commit on a read-only mount or on a handle opened to read.
        let Some(w) = w.filter(|_| self.is_writing(Handle(fh))) else {
            return Ok(Vec::new());
        };
        match close {
            true => w.finish(id, Handle(fh))?,
            false => w.flush(id, Handle(fh))?,
        }
        Ok(Vec::new())
    }

    fn forget(&self, nodeid: u64, nlookup: u64) {
        if let Some(id) = NodeId::new(nodeid) {
            self.fs.forget(id, nlookup);
        }
    }

    fn readdir(
        &self,
        dir: Result<NodeId, Errno>,
        fh: u64,
        offset: u64,
        size: u32,
    ) -> Result<Vec<u8>, Errno> {
        let dir = dir?;
        let mut out = DirBuf::new(size as usize);
        let dots = [(".", dir.get()), ("..", NodeId::ROOT.get())];
        for (i, (name, ino)) in dots.iter().enumerate().skip(offset as usize) {
            if !out.push(
                *ino,
                i as u64 + 1,
                rusty_fuse::NodeKind::Dir,
                name.as_bytes(),
            ) {
                return Ok(out.into_bytes());
            }
        }
        let start = offset.saturating_sub(DOTS);
        let verifier = match start {
            0 => Verifier::NONE,
            _ => *self
                .dirs
                .lock()
                .map_err(|_| Errno::Io)?
                .get(&fh)
                .ok_or(Errno::BadHandle)?,
        };
        let mut sink = Sink { out: &mut out };
        let next = self.fs.readdir(dir, Cookie(start), verifier, &mut sink)?;
        if let Some(v) = self.dirs.lock().map_err(|_| Errno::Io)?.get_mut(&fh) {
            *v = next;
        }
        Ok(out.into_bytes())
    }
}

/// Feeds backend entries into a reply, shifting cookies past `.` and `..`.
struct Sink<'a> {
    out: &'a mut DirBuf,
}

impl DirSink for Sink<'_> {
    fn push(&mut self, e: DirEntry<'_>) -> bool {
        match e.next.0.checked_add(DOTS) {
            Some(next) => self.out.push(e.id.get(), next, e.kind, e.name.as_bytes()),
            None => false,
        }
    }
}

/// Writes one reply as a single `writev`, as the kernel requires.
fn send(dev: &File, unique: u64, result: Result<Vec<u8>, i32>) -> std::io::Result<()> {
    let (code, body) = match result {
        Ok(body) => (0, body),
        Err(code) => (code, Vec::new()),
    };
    let header = proto::out_header(unique, code, body.len());
    match (&*dev).write_vectored(&[IoSlice::new(&header), IoSlice::new(&body)]) {
        Ok(_) => Ok(()),
        // The request was interrupted before we answered: nothing is waiting for it.
        Err(e) if e.raw_os_error() == Some(ENOENT) => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_fuse_conformance::MemFs;

    const SETXATTR: u32 = 21;
    const GETXATTR: u32 = 22;
    const LISTXATTR: u32 = 23;
    const REMOVEXATTR: u32 = 24;
    const FALLOCATE: u32 = 43;
    const RENAME_EXCHANGE: u32 = 2;

    /// A whole request as the kernel writes it: header, then `body`.
    fn wire(opcode: u32, body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(&((proto::IN_HEADER + body.len()) as u32).to_le_bytes());
        v.extend_from_slice(&opcode.to_le_bytes());
        v.extend_from_slice(&1u64.to_le_bytes()); // unique
        v.extend_from_slice(&1u64.to_le_bytes()); // nodeid
        v.resize(proto::IN_HEADER, 0);
        v.extend_from_slice(body);
        v
    }

    /// Decodes `bytes` with the real parser and hands the result to a writable session.
    fn answer(bytes: &[u8]) -> Result<Vec<u8>, i32> {
        let session = Session::writable(Arc::new(MemFs::new()));
        let h = proto::header(bytes).expect("header");
        let req = proto::parse(h, &bytes[proto::IN_HEADER..]).expect("body");
        match session.handle(h, req) {
            Step::Reply(r) => r,
            _ => panic!("expected a reply"),
        }
    }

    /// Without an `Xattrs` backend (`mount_rw`), and always for `fallocate`: `ENOSYS`
    /// (divergences LX-1, LX-3), which makes the kernel answer the caller `ENOTSUP` and stop asking. Bodies are the kernel's
    /// layouts; a supported opcode (`GETATTR`) is not `ENOSYS`, so the test can fail.
    #[test]
    fn xattr_without_a_backend_and_fallocate_answer_enosys() {
        let mut setx = Vec::new(); // fuse_setxattr_in: size, flags, then name NUL value
        setx.extend_from_slice(&1u32.to_le_bytes());
        setx.extend_from_slice(&0u32.to_le_bytes());
        setx.extend_from_slice(b"user.k\0v");
        let mut getx = vec![0u8; 8]; // fuse_getxattr_in: size, padding
        getx.extend_from_slice(b"user.k\0");
        let mut list = vec![0u8; 8];
        list[..4].copy_from_slice(&64u32.to_le_bytes());
        let falloc = [0u8; 32]; // fuse_fallocate_in: fh, offset, length, mode, padding
        for (op, body) in [
            (SETXATTR, setx),
            (GETXATTR, getx.clone()),
            (LISTXATTR, list),
            (REMOVEXATTR, b"user.k\0".to_vec()),
            (FALLOCATE, falloc.to_vec()),
        ] {
            assert_eq!(answer(&wire(op, &body)), Err(ENOSYS), "opcode {op}");
        }
        let getattr = wire(3, &[0u8; 16]);
        assert_ne!(answer(&getattr), Err(ENOSYS));
    }

    /// A `RENAME2` carrying `RENAME_EXCHANGE` is refused with `EINVAL` when it reaches a
    /// writable session (divergence LX-2). A read-only mount (`MS_RDONLY`) fails it with
    /// `EROFS` in the kernel before this point.
    #[test]
    fn rename_exchange_is_refused() {
        let mut body = Vec::new(); // fuse_rename2_in: newdir, flags, padding, then two names
        body.extend_from_slice(&1u64.to_le_bytes());
        body.extend_from_slice(&RENAME_EXCHANGE.to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(b"a\0b\0");
        assert_eq!(answer(&wire(45, &body)), Err(EINVAL));
    }

    fn setx(flags: u32, name: &[u8], value: &[u8]) -> Vec<u8> {
        let mut b = (value.len() as u32).to_le_bytes().to_vec();
        b.extend_from_slice(&flags.to_le_bytes());
        b.extend_from_slice(name);
        b.push(0);
        b.extend_from_slice(value);
        wire(SETXATTR, &b)
    }

    fn getx(op: u32, size: u32, name: &[u8]) -> Vec<u8> {
        let mut b = size.to_le_bytes().to_vec();
        b.extend_from_slice(&[0; 4]);
        b.extend_from_slice(name);
        if !name.is_empty() {
            b.push(0);
        }
        wire(op, &b)
    }

    /// With a backend, the four opcodes reach it through the real parser, with the kernel's
    /// reply shapes: a size-0 query gets the length, a short buffer `ERANGE`, a miss `ENODATA`.
    #[test]
    fn xattr_round_trip_through_the_wire() {
        let fs = Arc::new(MemFs::new());
        let session = Session::writable(fs.clone()).with_xattrs(fs);
        let ask = |bytes: Vec<u8>| {
            let h = proto::header(&bytes).expect("header");
            let req = proto::parse(h, &bytes[proto::IN_HEADER..]).expect("body");
            match session.handle(h, req) {
                Step::Reply(r) => r,
                _ => panic!("expected a reply"),
            }
        };
        const ENODATA: i32 = 61;
        const EEXIST: i32 = 17;
        assert_eq!(ask(getx(GETXATTR, 16, b"user.k")), Err(ENODATA));
        assert_eq!(ask(setx(2, b"user.k", b"vv")), Err(ENODATA)); // XATTR_REPLACE, absent
        assert_eq!(ask(setx(1, b"user.k", b"vv")), Ok(vec![]));
        assert_eq!(ask(setx(1, b"user.k", b"vv")), Err(EEXIST)); // XATTR_CREATE, present
        for bad in [3, 4, 5] {
            // both flags, an unknown bit, an unknown bit with CREATE: refused, nothing stored
            assert_eq!(ask(setx(bad, b"user.z", b"vv")), Err(EINVAL), "flags {bad}");
        }
        assert_eq!(ask(getx(GETXATTR, 16, b"user.z")), Err(ENODATA));
        assert_eq!(ask(getx(GETXATTR, 16, b"user.k")), Ok(b"vv".to_vec()));
        assert_eq!(
            ask(getx(GETXATTR, 0, b"user.k")),
            Ok(proto::xattr_size_out(2))
        );
        assert_eq!(ask(getx(GETXATTR, 1, b"user.k")), Err(ERANGE));
        assert_eq!(ask(getx(LISTXATTR, 0, b"")), Ok(proto::xattr_size_out(7)));
        assert_eq!(ask(getx(LISTXATTR, 16, b"")), Ok(b"user.k\0".to_vec()));
        assert_eq!(ask(wire(REMOVEXATTR, b"user.k\0")), Ok(vec![]));
        assert_eq!(ask(wire(REMOVEXATTR, b"user.k\0")), Err(ENODATA));
    }
}
