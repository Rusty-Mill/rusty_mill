//! The request loop: reads kernel requests from `/dev/fuse` and answers them
//! from a [`Filesystem`].

use std::collections::HashMap;
use std::fs::File;
use std::io::{IoSlice, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rusty_fuse::{
    Cookie, DirEntry, DirSink, Errno, Filesystem, Handle, Name, NodeId, OpenFlags, Verifier,
};

use crate::proto::{self, DirBuf, Header, Request};

const EINTR: i32 = 4;
const ENOENT: i32 = 2;
const ENODEV: i32 = 19;
const EINVAL: i32 = 22;
const ENOSYS: i32 = 38;
const EPROTO: i32 = 71;
const O_ACCMODE: u32 = 3;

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
        Errno::NotSupported => 95,
        Errno::Conflict => 16,
        // Perm, and any error added to the port later.
        _ => 1,
    }
}

/// Offsets 1 and 2 are `.` and `..`; the backend's cookies follow.
const DOTS: u64 = 2;

/// The state one mount shares between its worker threads.
pub struct Session<F> {
    fs: Arc<F>,
    /// Open directories: handle to the verifier the backend last returned.
    dirs: Mutex<HashMap<u64, Verifier>>,
    next_dir: AtomicU64,
}

/// What a worker does after a request.
enum Step {
    Reply(Result<Vec<u8>, i32>),
    NoReply,
    End(Vec<u8>),
}

impl<F: Filesystem> Session<F> {
    #[must_use]
    pub fn new(fs: Arc<F>) -> Self {
        Self {
            fs,
            dirs: Mutex::new(HashMap::new()),
            next_dir: AtomicU64::new(1),
        }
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
            Request::GetAttr => reply((|| {
                let id = node()?;
                let attr = self.fs.getattr(id)?;
                Ok(proto::attr_out(id.get(), &attr, rusty_fuse::Ttl::ZERO))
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
                Ok(proto::open_out(fh.0))
            })()),
            Request::Read { fh, offset, size } => reply((|| {
                let mut data = vec![0u8; size.min(proto::MAX_WRITE) as usize];
                let n = self.fs.read(node()?, Handle(fh), offset, &mut data)?;
                data.truncate(n);
                Ok(data)
            })()),
            Request::Release { fh } => {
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
            Request::Other(_) => Step::Reply(Err(ENOSYS)),
        }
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
