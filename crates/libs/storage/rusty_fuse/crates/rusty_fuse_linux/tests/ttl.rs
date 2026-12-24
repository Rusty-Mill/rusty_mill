//! Attribute and name TTLs with invalidation, through a real mount: a cached
//! answer is kept until the backend says it changed. Needs root and `/dev/fuse`
//! (else each test prints `SKIPPED` and passes).

#![cfg(target_os = "linux")]

use std::fs;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

use rusty_fuse::{
    Attr, Cookie, DirSink, Entry, Errno, Filesystem, Handle, Name, NodeId, Ttl, Verifier,
};
use rusty_fuse_conformance::MemFs;

mod support;

use support::Mounted;

const TTL: Ttl = Ttl(Duration::from_secs(3600));

/// `MemFs` whose `hello.txt` can change size or vanish behind the mount's back,
/// answering with a long TTL and counting the calls that reach it.
struct Watched {
    inner: MemFs,
    size: AtomicU64,
    gone: AtomicBool,
    getattrs: AtomicU64,
    lookups: AtomicU64,
}

impl Watched {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: MemFs::with_fixture().expect("fixture"),
            size: AtomicU64::new(10),
            gone: AtomicBool::new(false),
            getattrs: AtomicU64::new(0),
            lookups: AtomicU64::new(0),
        })
    }

    fn hello(&self) -> NodeId {
        let e = self
            .inner
            .lookup(NodeId::ROOT, Name::new(b"hello.txt").unwrap());
        e.expect("hello.txt").id
    }

    fn sized(&self, mut attr: Attr, id: NodeId) -> Attr {
        if id == self.hello() {
            attr.size = self.size.load(SeqCst);
        }
        attr
    }
}

impl Filesystem for Watched {
    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        self.lookups.fetch_add(1, SeqCst);
        if self.gone.load(SeqCst) && name.as_bytes() == b"hello.txt" {
            return Err(Errno::NoEnt);
        }
        let mut e = self.inner.lookup(parent, name)?;
        e.attr = self.sized(e.attr, e.id);
        e.ttl = TTL;
        Ok(e)
    }

    fn getattr(&self, id: NodeId) -> Result<Attr, Errno> {
        self.getattrs.fetch_add(1, SeqCst);
        Ok(self.sized(self.inner.getattr(id)?, id))
    }

    fn attr_ttl(&self, _id: NodeId) -> Ttl {
        TTL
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

    fn read(&self, id: NodeId, fh: Handle, offset: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        self.inner.read(id, fh, offset, buf)
    }
}

fn mounted(fs: &Arc<Watched>) -> Option<Mounted> {
    Mounted::new("ttl", fs.clone())
}

#[test]
fn attributes_are_served_from_cache_until_invalidated() {
    let fs = Watched::new();
    let Some(m) = mounted(&fs) else { return };
    let file = m.path("hello.txt");
    assert_eq!(fs::metadata(&file).expect("stat").len(), 10);

    fs.size.store(99, SeqCst); // changed behind the mount's back
    let before = fs.getattrs.load(SeqCst);
    assert_eq!(fs::metadata(&file).expect("stat").len(), 10, "cached");
    assert_eq!(
        fs.getattrs.load(SeqCst),
        before,
        "no call reached the backend"
    );

    m.invalidator().inode(fs.hello()).expect("invalidate");
    assert_eq!(fs::metadata(&file).expect("stat").len(), 99, "dropped");
    let refreshed = fs.getattrs.load(SeqCst);
    assert!(refreshed > before);

    // The GETATTR reply carries `attr_ttl`: the next stat is cached again.
    assert_eq!(fs::metadata(&file).expect("stat").len(), 99);
    assert_eq!(fs.getattrs.load(SeqCst), refreshed, "GETATTR was cached");
}

#[test]
fn names_are_served_from_cache_until_invalidated() {
    let fs = Watched::new();
    let Some(m) = mounted(&fs) else { return };
    let file = m.path("hello.txt");
    fs::metadata(&file).expect("stat");

    fs.gone.store(true, SeqCst);
    let before = fs.lookups.load(SeqCst);
    fs::metadata(&file).expect("still cached");
    assert_eq!(fs.lookups.load(SeqCst), before);

    let name = Name::new(b"hello.txt").unwrap();
    m.invalidator()
        .entry(NodeId::ROOT, name)
        .expect("invalidate");
    let err = fs::metadata(&file).expect_err("gone");
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn invalidating_what_the_kernel_never_cached_is_fine() {
    let fs = Watched::new();
    let Some(m) = mounted(&fs) else { return };
    let inv = m.invalidator();
    inv.inode(NodeId::new(9999).unwrap())
        .expect("unknown inode");
    inv.entry(NodeId::ROOT, Name::new(b"nope").unwrap())
        .expect("unknown name");
}
