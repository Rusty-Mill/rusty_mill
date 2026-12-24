//! The FUSE kernel protocol, sans I/O: parse a request, encode a reply body.
//! Layouts follow `include/uapi/linux/fuse.h`, protocol 7.31; all integers are
//! little-endian.

use std::time::{SystemTime, UNIX_EPOCH};

use rusty_fuse::{Attr, Entry, NodeKind, Ttl};

/// Bytes of `struct fuse_in_header`.
pub const IN_HEADER: usize = 40;
/// Bytes of `struct fuse_out_header`.
pub const OUT_HEADER: usize = 16;
/// The protocol minor this adapter speaks; the kernel's is lowered to it.
pub const MINOR: u32 = 31;
/// The oldest kernel minor whose `fuse_init_out` this adapter can fill.
pub const MIN_MINOR: u32 = 23;
/// Largest write (and so largest request body) announced to the kernel.
pub const MAX_WRITE: u32 = 128 * 1024;

const LOOKUP: u32 = 1;
const FORGET: u32 = 2;
const GETATTR: u32 = 3;
const SETATTR: u32 = 4;
const READLINK: u32 = 5;
const MKDIR: u32 = 9;
const UNLINK: u32 = 10;
const RMDIR: u32 = 11;
const RENAME: u32 = 12;
const OPEN: u32 = 14;
const READ: u32 = 15;
const WRITE: u32 = 16;
const STATFS: u32 = 17;
const RELEASE: u32 = 18;
const FSYNC: u32 = 20;
const FLUSH: u32 = 25;
const INIT: u32 = 26;
const OPENDIR: u32 = 27;
const READDIR: u32 = 28;
const RELEASEDIR: u32 = 29;
const CREATE: u32 = 35;
const INTERRUPT: u32 = 36;
const DESTROY: u32 = 38;
const BATCH_FORGET: u32 = 42;
const RENAME2: u32 = 45;
const SETXATTR: u32 = 21;
const GETXATTR: u32 = 22;
const LISTXATTR: u32 = 23;
const REMOVEXATTR: u32 = 24;

/// `FATTR_SIZE`, `FATTR_FH` of `struct fuse_setattr_in`.
const FATTR_SIZE: u32 = 1 << 3;
const FATTR_FH: u32 = 1 << 6;
/// `FUSE_GETATTR_FH` of `struct fuse_getattr_in`.
const GETATTR_FH: u32 = 1;

/// `struct fuse_in_header`, less the length and the credentials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub opcode: u32,
    pub unique: u64,
    pub nodeid: u64,
}

/// One request the adapter understands. Anything else is [`Request::Other`].
#[derive(Debug, PartialEq, Eq)]
pub enum Request<'a> {
    Init {
        major: u32,
        minor: u32,
        max_readahead: u32,
    },
    Destroy,
    Lookup {
        name: &'a [u8],
    },
    Forget {
        nlookup: u64,
    },
    BatchForget(Vec<(u64, u64)>),
    GetAttr {
        fh: Option<u64>,
    },
    OpenDir,
    ReadDir {
        fh: u64,
        offset: u64,
        size: u32,
    },
    ReleaseDir {
        fh: u64,
    },
    Open {
        flags: u32,
    },
    Read {
        fh: u64,
        offset: u64,
        size: u32,
    },
    Release {
        fh: u64,
    },
    ReadLink,
    StatFs,
    Interrupt,
    Write {
        fh: u64,
        offset: u64,
        data: &'a [u8],
    },
    /// Only the parts the adapter acts on: a new size, and the handle it came with.
    SetAttr {
        size: Option<u64>,
        fh: Option<u64>,
    },
    Flush {
        fh: u64,
    },
    Fsync {
        fh: u64,
    },
    Create {
        flags: u32,
        name: &'a [u8],
    },
    Mkdir {
        name: &'a [u8],
    },
    Unlink {
        name: &'a [u8],
    },
    Rmdir {
        name: &'a [u8],
    },
    /// `flags` is `renameat2`'s, zero for a plain rename.
    Rename {
        newdir: u64,
        flags: u32,
        name: &'a [u8],
        new_name: &'a [u8],
    },
    /// `flags` is `XATTR_CREATE` (1) or `XATTR_REPLACE` (2), or zero.
    SetXattr {
        flags: u32,
        name: &'a [u8],
        value: &'a [u8],
    },
    /// `size` is the caller's buffer, zero to ask for the length only.
    GetXattr {
        size: u32,
        name: &'a [u8],
    },
    ListXattr {
        size: u32,
    },
    RemoveXattr {
        name: &'a [u8],
    },
    Other(u32),
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// The first NUL-terminated name of `body`, and the one after it if there is one.
fn names(body: &[u8]) -> Option<(&[u8], Option<&[u8]>)> {
    let end = body.iter().position(|&b| b == 0)?;
    let rest = &body[end + 1..];
    let second = rest.iter().position(|&b| b == 0).map(|e| &rest[..e]);
    Some((&body[..end], second))
}

/// Reads the header of `buf`, a whole request as one `read` returned it.
/// `None` when it is shorter than a header or its length field disagrees.
#[must_use]
pub fn header(buf: &[u8]) -> Option<Header> {
    if u32_at(buf, 0)? as usize != buf.len() {
        return None;
    }
    Some(Header {
        opcode: u32_at(buf, 4)?,
        unique: u64_at(buf, 8)?,
        nodeid: u64_at(buf, 16)?,
    })
}

/// Parses the body of a request. `None` when the body is too short for its opcode.
#[must_use]
pub fn parse<'a>(h: Header, body: &'a [u8]) -> Option<Request<'a>> {
    Some(match h.opcode {
        INIT => Request::Init {
            major: u32_at(body, 0)?,
            minor: u32_at(body, 4)?,
            max_readahead: u32_at(body, 8)?,
        },
        DESTROY => Request::Destroy,
        LOOKUP => Request::Lookup {
            name: body
                .split(|&b| b == 0)
                .next()
                .filter(|_| body.contains(&0))?,
        },
        FORGET => Request::Forget {
            nlookup: u64_at(body, 0)?,
        },
        BATCH_FORGET => {
            let count = u32_at(body, 0)? as usize;
            let list = body.get(8..)?;
            let entries = (0..count)
                .map(|i| Some((u64_at(list, i * 16)?, u64_at(list, i * 16 + 8)?)))
                .collect::<Option<Vec<_>>>()?;
            Request::BatchForget(entries)
        }
        GETATTR => {
            let fh = (u32_at(body, 0)? & GETATTR_FH != 0)
                .then(|| u64_at(body, 8))
                .flatten();
            Request::GetAttr { fh }
        }
        OPENDIR => Request::OpenDir,
        READDIR => Request::ReadDir {
            fh: u64_at(body, 0)?,
            offset: u64_at(body, 8)?,
            size: u32_at(body, 16)?,
        },
        RELEASEDIR => Request::ReleaseDir {
            fh: u64_at(body, 0)?,
        },
        OPEN => Request::Open {
            flags: u32_at(body, 0)?,
        },
        READ => Request::Read {
            fh: u64_at(body, 0)?,
            offset: u64_at(body, 8)?,
            size: u32_at(body, 16)?,
        },
        RELEASE => Request::Release {
            fh: u64_at(body, 0)?,
        },
        READLINK => Request::ReadLink,
        STATFS => Request::StatFs,
        INTERRUPT => Request::Interrupt,
        WRITE => {
            let size = u32_at(body, 16)? as usize;
            Request::Write {
                fh: u64_at(body, 0)?,
                offset: u64_at(body, 8)?,
                data: body.get(40..40usize.checked_add(size)?)?,
            }
        }
        SETATTR => {
            let valid = u32_at(body, 0)?;
            Request::SetAttr {
                size: (valid & FATTR_SIZE != 0)
                    .then(|| u64_at(body, 16))
                    .flatten(),
                fh: (valid & FATTR_FH != 0).then(|| u64_at(body, 8)).flatten(),
            }
        }
        FLUSH => Request::Flush {
            fh: u64_at(body, 0)?,
        },
        FSYNC => Request::Fsync {
            fh: u64_at(body, 0)?,
        },
        CREATE => Request::Create {
            flags: u32_at(body, 0)?,
            name: names(body.get(16..)?)?.0,
        },
        MKDIR => Request::Mkdir {
            name: names(body.get(8..)?)?.0,
        },
        UNLINK => Request::Unlink {
            name: names(body)?.0,
        },
        RMDIR => Request::Rmdir {
            name: names(body)?.0,
        },
        RENAME | RENAME2 => {
            let (flags, names_at) = if h.opcode == RENAME2 {
                (u32_at(body, 8)?, 16)
            } else {
                (0, 8)
            };
            let (name, new_name) = names(body.get(names_at..)?)?;
            Request::Rename {
                newdir: u64_at(body, 0)?,
                flags,
                name,
                new_name: new_name?,
            }
        }
        SETXATTR => {
            // fuse_setxattr_in is 8 bytes: FUSE_SETXATTR_EXT is never negotiated.
            let size = u32_at(body, 0)? as usize;
            let rest = body.get(8..)?;
            let end = rest.iter().position(|&b| b == 0)?;
            Request::SetXattr {
                flags: u32_at(body, 4)?,
                name: &rest[..end],
                value: rest.get(end + 1..end + 1 + size)?,
            }
        }
        GETXATTR => Request::GetXattr {
            size: u32_at(body, 0)?,
            name: names(body.get(8..)?)?.0,
        },
        LISTXATTR => Request::ListXattr {
            size: u32_at(body, 0)?,
        },
        REMOVEXATTR => Request::RemoveXattr {
            name: names(body)?.0,
        },
        other => Request::Other(other),
    })
}

/// The first 16 bytes of a reply: `struct fuse_out_header` for `payload_len` bytes after it.
#[must_use]
pub fn out_header(unique: u64, errno: i32, payload_len: usize) -> [u8; OUT_HEADER] {
    let mut h = [0u8; OUT_HEADER];
    h[..4].copy_from_slice(&((OUT_HEADER + payload_len) as u32).to_le_bytes());
    h[4..8].copy_from_slice(&(-errno).to_le_bytes());
    h[8..].copy_from_slice(&unique.to_le_bytes());
    h
}

fn put32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn put64(v: &mut Vec<u8>, x: u64) {
    v.extend_from_slice(&x.to_le_bytes());
}

fn secs_nanos(t: SystemTime) -> (u64, u32) {
    t.duration_since(UNIX_EPOCH)
        .map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()))
}

const S_IFDIR: u32 = 0o040_000;
const S_IFREG: u32 = 0o100_000;
const S_IFLNK: u32 = 0o120_000;

/// The `d_type` of a kind.
#[must_use]
pub fn dirent_type(kind: NodeKind) -> u32 {
    match kind {
        NodeKind::Dir => 4,
        NodeKind::File => 8,
        NodeKind::Symlink => 10,
    }
}

/// `struct fuse_attr`, 88 bytes, for node `ino`.
fn put_attr(v: &mut Vec<u8>, ino: u64, a: &Attr) {
    let (mtime, mnsec) = secs_nanos(a.mtime);
    let (ctime, cnsec) = secs_nanos(a.ctime);
    let kind = match a.kind {
        NodeKind::Dir => S_IFDIR,
        NodeKind::File => S_IFREG,
        NodeKind::Symlink => S_IFLNK,
    };
    put64(v, ino);
    put64(v, a.size);
    put64(v, a.size.div_ceil(512));
    for t in [mtime, mtime, ctime] {
        put64(v, t); // atime is the modification time
    }
    for n in [mnsec, mnsec, cnsec] {
        put32(v, n);
    }
    put32(v, kind | u32::from(a.perm));
    put32(v, a.nlink);
    put32(v, a.uid);
    put32(v, a.gid);
    put32(v, 0); // rdev
    put32(v, 4096); // blksize
    put32(v, 0); // flags
}

fn put_ttl(v: &mut Vec<u8>, ttl: Ttl) {
    put64(v, ttl.0.as_secs());
    put32(v, ttl.0.subsec_nanos());
}

/// `struct fuse_entry_out`, 128 bytes.
#[must_use]
pub fn entry_out(e: &Entry) -> Vec<u8> {
    let mut v = Vec::with_capacity(128);
    put64(&mut v, e.id.get());
    put64(&mut v, e.generation);
    put64(&mut v, e.ttl.0.as_secs()); // entry_valid
    put64(&mut v, e.ttl.0.as_secs()); // attr_valid
    put32(&mut v, e.ttl.0.subsec_nanos());
    put32(&mut v, e.ttl.0.subsec_nanos());
    put_attr(&mut v, e.id.get(), &e.attr);
    v
}

/// `struct fuse_attr_out`, 104 bytes.
#[must_use]
pub fn attr_out(ino: u64, a: &Attr, ttl: Ttl) -> Vec<u8> {
    let mut v = Vec::with_capacity(104);
    put_ttl(&mut v, ttl);
    put32(&mut v, 0); // dummy
    put_attr(&mut v, ino, a);
    v
}

const NOTIFY_INVAL_INODE: i32 = 2;
const NOTIFY_INVAL_ENTRY: i32 = 3;

/// An unsolicited message to the kernel: `unique` 0, and the notify code where an
/// error would be.
fn notify(code: i32, body: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(OUT_HEADER + body.len());
    put32(&mut v, (OUT_HEADER + body.len()) as u32);
    v.extend_from_slice(&code.to_le_bytes());
    put64(&mut v, 0);
    v.extend_from_slice(body);
    v
}

/// `FUSE_NOTIFY_INVAL_INODE` for the whole of `ino`: its attributes and cached data.
#[must_use]
pub fn notify_inval_inode(ino: u64) -> Vec<u8> {
    let mut b = Vec::with_capacity(24);
    put64(&mut b, ino);
    put64(&mut b, 0); // offset
    put64(&mut b, 0); // length 0: to the end
    notify(NOTIFY_INVAL_INODE, &b)
}

/// `FUSE_NOTIFY_INVAL_ENTRY`: the kernel forgets that `name` is in `parent`.
#[must_use]
pub fn notify_inval_entry(parent: u64, name: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(16 + name.len() + 1);
    put64(&mut b, parent);
    put32(&mut b, name.len() as u32);
    put32(&mut b, 0); // padding
    b.extend_from_slice(name);
    b.push(0);
    notify(NOTIFY_INVAL_ENTRY, &b)
}

/// `struct fuse_write_out`, 8 bytes.
#[must_use]
pub fn write_out(size: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(8);
    put32(&mut v, size as u32);
    put32(&mut v, 0);
    v
}

/// The reply to `CREATE`: an entry, then an open.
#[must_use]
pub fn create_out(e: &Entry, fh: u64) -> Vec<u8> {
    let mut v = entry_out(e);
    v.extend(open_out(fh));
    v
}

/// `FOPEN_DIRECT_IO`: reads and writes go to the backend, never to the page cache.
const FOPEN_DIRECT_IO: u32 = 1;

/// `struct fuse_open_out`, 16 bytes. Direct I/O, because a handle may hold content
/// pinned at its open and the kernel's page cache is shared by every handle of a file.
#[must_use]
pub fn open_out(fh: u64) -> Vec<u8> {
    let mut v = Vec::with_capacity(16);
    put64(&mut v, fh);
    put32(&mut v, FOPEN_DIRECT_IO);
    put32(&mut v, 0);
    v
}

/// `struct fuse_getxattr_out`: the length a caller's size-0 query needs.
#[must_use]
pub fn xattr_size_out(len: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(8);
    put32(&mut v, len as u32);
    put32(&mut v, 0);
    v
}

/// `struct fuse_init_out`, 64 bytes, speaking `minor` and offering no optional feature.
#[must_use]
pub fn init_out(minor: u32, max_readahead: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(64);
    put32(&mut v, 7);
    put32(&mut v, minor);
    put32(&mut v, max_readahead);
    put32(&mut v, 0); // flags
    v.extend_from_slice(&16u16.to_le_bytes()); // max_background
    v.extend_from_slice(&12u16.to_le_bytes()); // congestion_threshold
    put32(&mut v, MAX_WRITE);
    put32(&mut v, 1); // time_gran
    v.extend_from_slice(&32u16.to_le_bytes()); // max_pages
    v.resize(64, 0);
    v
}

/// `struct fuse_statfs_out`, 80 bytes: an empty, read-only volume.
#[must_use]
pub fn statfs_out() -> Vec<u8> {
    let mut v = Vec::with_capacity(80);
    for x in [0u64; 5] {
        put64(&mut v, x); // blocks bfree bavail files ffree
    }
    for x in [4096u32, rusty_fuse::NAME_MAX as u32, 4096] {
        put32(&mut v, x); // bsize namelen frsize
    }
    v.resize(80, 0);
    v
}

/// A `READDIR` reply being filled with `struct fuse_dirent` records, each padded to 8 bytes.
pub struct DirBuf {
    buf: Vec<u8>,
    cap: usize,
}

impl DirBuf {
    /// An empty reply of at most `cap` bytes.
    #[must_use]
    pub fn new(cap: usize) -> Self {
        Self {
            buf: Vec::new(),
            cap,
        }
    }

    /// Appends an entry whose resume offset is `next`; `false` (nothing added) when it does not fit.
    pub fn push(&mut self, ino: u64, next: u64, kind: NodeKind, name: &[u8]) -> bool {
        let reclen = (24 + name.len()).next_multiple_of(8);
        if self.buf.len() + reclen > self.cap {
            return false;
        }
        put64(&mut self.buf, ino);
        put64(&mut self.buf, next);
        put32(&mut self.buf, name.len() as u32);
        put32(&mut self.buf, dirent_type(kind));
        self.buf.extend_from_slice(name);
        self.buf
            .resize(self.buf.len() + reclen - 24 - name.len(), 0);
        true
    }

    /// The reply body.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notifications_are_unique_zero_with_the_notify_code() {
        let m = notify_inval_inode(7);
        assert_eq!(m.len(), 40);
        assert_eq!(u32::from_le_bytes(m[..4].try_into().unwrap()), 40);
        assert_eq!(i32::from_le_bytes(m[4..8].try_into().unwrap()), 2);
        assert_eq!(&m[8..16], &[0u8; 8]);
        assert_eq!(u64::from_le_bytes(m[16..24].try_into().unwrap()), 7);

        let m = notify_inval_entry(3, b"ab");
        assert_eq!(m.len(), 16 + 16 + 3);
        assert_eq!(i32::from_le_bytes(m[4..8].try_into().unwrap()), 3);
        assert_eq!(u32::from_le_bytes(m[24..28].try_into().unwrap()), 2);
        assert_eq!(&m[32..], b"ab\0");
    }

    fn request(opcode: u32, nodeid: u64, body: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        put32(&mut v, (IN_HEADER + body.len()) as u32);
        put32(&mut v, opcode);
        put64(&mut v, 77);
        put64(&mut v, nodeid);
        v.resize(IN_HEADER, 0);
        v.extend_from_slice(body);
        v
    }

    fn parsed(opcode: u32, body: &[u8]) -> Option<Request<'_>> {
        parse(
            Header {
                opcode,
                unique: 1,
                nodeid: 1,
            },
            body,
        )
    }

    #[test]
    fn a_header_needs_its_own_length() {
        let r = request(GETATTR, 9, &[]);
        assert_eq!(
            header(&r),
            Some(Header {
                opcode: GETATTR,
                unique: 77,
                nodeid: 9
            })
        );
        assert_eq!(header(&r[..IN_HEADER - 1]), None);
        let mut long = r.clone();
        long.push(0);
        assert_eq!(header(&long), None);
    }

    #[test]
    fn lookup_takes_a_nul_terminated_name() {
        assert_eq!(
            parsed(LOOKUP, b"a.md\0"),
            Some(Request::Lookup { name: b"a.md" })
        );
        assert_eq!(parsed(LOOKUP, b"a.md"), None);
        assert_eq!(parsed(LOOKUP, b""), None);
    }

    #[test]
    fn read_and_readdir_carry_handle_offset_and_size() {
        let mut b = Vec::new();
        put64(&mut b, 5);
        put64(&mut b, 4096);
        put32(&mut b, 100);
        b.resize(40, 0);
        let want = Request::Read {
            fh: 5,
            offset: 4096,
            size: 100,
        };
        assert_eq!(parsed(READ, &b), Some(want));
        assert!(matches!(
            parsed(READDIR, &b),
            Some(Request::ReadDir {
                fh: 5,
                offset: 4096,
                size: 100
            })
        ));
        assert_eq!(parsed(READ, &b[..19]), None);
    }

    #[test]
    fn batch_forget_checks_its_count_against_the_body() {
        let mut b = Vec::new();
        put32(&mut b, 2);
        put32(&mut b, 0);
        for x in [3u64, 1, 4, 2] {
            put64(&mut b, x);
        }
        assert_eq!(
            parsed(BATCH_FORGET, &b),
            Some(Request::BatchForget(vec![(3, 1), (4, 2)]))
        );
        assert_eq!(parsed(BATCH_FORGET, &b[..b.len() - 1]), None);
        b[0] = 200;
        assert_eq!(parsed(BATCH_FORGET, &b), None);
    }

    #[test]
    fn write_carries_its_data_and_is_cut_to_its_size() {
        let mut b = Vec::new();
        for x in [4u64, 10] {
            put64(&mut b, x);
        }
        put32(&mut b, 3);
        b.resize(40, 0);
        b.extend_from_slice(b"abcdef");
        assert_eq!(
            parsed(WRITE, &b),
            Some(Request::Write {
                fh: 4,
                offset: 10,
                data: b"abc"
            })
        );
        assert_eq!(
            parsed(WRITE, &b[..42]),
            None,
            "the data is shorter than its size"
        );
    }

    #[test]
    fn setattr_reports_only_a_size_and_its_handle() {
        let mut b = vec![0u8; 88];
        b[0..4].copy_from_slice(&(FATTR_SIZE | FATTR_FH | 1).to_le_bytes()); // size, fh, mode
        b[8..16].copy_from_slice(&9u64.to_le_bytes());
        b[16..24].copy_from_slice(&0u64.to_le_bytes());
        assert_eq!(
            parsed(SETATTR, &b),
            Some(Request::SetAttr {
                size: Some(0),
                fh: Some(9)
            })
        );
        b[0..4].copy_from_slice(&1u32.to_le_bytes()); // mode only
        assert_eq!(
            parsed(SETATTR, &b),
            Some(Request::SetAttr {
                size: None,
                fh: None
            })
        );
    }

    #[test]
    fn names_follow_their_fixed_part() {
        let mut create = vec![0u8; 16];
        create[0..4].copy_from_slice(&2u32.to_le_bytes());
        create.extend_from_slice(b"new.md\0");
        assert_eq!(
            parsed(CREATE, &create),
            Some(Request::Create {
                flags: 2,
                name: b"new.md"
            })
        );
        let mut mkdir = vec![0u8; 8];
        mkdir.extend_from_slice(b"d\0");
        assert_eq!(parsed(MKDIR, &mkdir), Some(Request::Mkdir { name: b"d" }));
        assert_eq!(parsed(UNLINK, b"x\0"), Some(Request::Unlink { name: b"x" }));
        assert_eq!(parsed(RMDIR, b"x"), None);
    }

    #[test]
    fn rename_takes_two_names_and_rename2_flags() {
        let mut v1 = Vec::new();
        put64(&mut v1, 7);
        v1.extend_from_slice(b"a\0b\0");
        let want = Request::Rename {
            newdir: 7,
            flags: 0,
            name: b"a",
            new_name: b"b",
        };
        assert_eq!(parsed(RENAME, &v1), Some(want));
        let mut v2 = Vec::new();
        put64(&mut v2, 7);
        put32(&mut v2, 1);
        put32(&mut v2, 0);
        v2.extend_from_slice(b"a\0b\0");
        let want = Request::Rename {
            newdir: 7,
            flags: 1,
            name: b"a",
            new_name: b"b",
        };
        assert_eq!(parsed(RENAME2, &v2), Some(want));
        assert_eq!(
            parsed(RENAME, &v1[..10]),
            None,
            "the second name is missing"
        );
    }

    #[test]
    fn getattr_names_a_handle_only_when_flagged() {
        let mut b = vec![0u8; 16];
        b[8..16].copy_from_slice(&5u64.to_le_bytes());
        assert_eq!(parsed(GETATTR, &b), Some(Request::GetAttr { fh: None }));
        b[0..4].copy_from_slice(&GETATTR_FH.to_le_bytes());
        assert_eq!(parsed(GETATTR, &b), Some(Request::GetAttr { fh: Some(5) }));
    }

    #[test]
    fn xattr_requests_carry_names_values_and_sizes() {
        let mut set = Vec::new();
        put32(&mut set, 2);
        put32(&mut set, 1);
        set.extend_from_slice(b"user.k\0vv");
        let want = Request::SetXattr {
            flags: 1,
            name: b"user.k",
            value: b"vv",
        };
        assert_eq!(parsed(SETXATTR, &set), Some(want));
        set.truncate(set.len() - 1); // value shorter than its size
        assert_eq!(parsed(SETXATTR, &set), None);
        let mut get = vec![0u8; 8];
        get[0] = 9;
        get.extend_from_slice(b"user.k\0");
        let want = Request::GetXattr {
            size: 9,
            name: b"user.k",
        };
        assert_eq!(parsed(GETXATTR, &get), Some(want));
        assert_eq!(
            parsed(LISTXATTR, &get[..8]),
            Some(Request::ListXattr { size: 9 })
        );
        let want = Request::RemoveXattr { name: b"user.k" };
        assert_eq!(parsed(REMOVEXATTR, b"user.k\0"), Some(want));
        assert_eq!(parsed(REMOVEXATTR, b"user.k"), None);
        assert_eq!(xattr_size_out(5), [5, 0, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn unknown_opcodes_are_kept_for_an_enosys_reply() {
        assert_eq!(parsed(34, &[]), Some(Request::Other(34)));
    }

    #[test]
    fn replies_have_the_kernel_sizes() {
        let a = Attr {
            kind: NodeKind::File,
            size: 513,
            perm: 0o444,
            nlink: 1,
            uid: 1,
            gid: 2,
            mtime: UNIX_EPOCH,
            ctime: UNIX_EPOCH,
        };
        let id = rusty_fuse::NodeId::new(5).expect("id");
        let e = Entry {
            id,
            generation: 0,
            attr: a,
            ttl: Ttl::ZERO,
        };
        assert_eq!(entry_out(&e).len(), 128);
        assert_eq!(attr_out(5, &a, Ttl::ZERO).len(), 104);
        assert_eq!(open_out(1).len(), 16);
        assert_eq!(u32_at(&open_out(1), 8), Some(FOPEN_DIRECT_IO));
        assert_eq!(init_out(MINOR, 0).len(), 64);
        assert_eq!(statfs_out().len(), 80);
        let attr = attr_out(5, &a, Ttl::ZERO);
        assert_eq!(u64_at(&attr, 16), Some(5)); // ino
        assert_eq!(u64_at(&attr, 32), Some(2)); // 513 bytes = 2 blocks
        assert_eq!(u32_at(&attr, 16 + 60), Some(S_IFREG | 0o444));
    }

    #[test]
    fn an_error_reply_is_a_header_with_a_negative_errno() {
        let h = out_header(9, 2, 0);
        assert_eq!(u32_at(&h, 0), Some(16));
        assert_eq!(i32::from_le_bytes(h[4..8].try_into().expect("4")), -2);
        assert_eq!(u64_at(&h, 8), Some(9));
    }

    #[test]
    fn directory_records_are_padded_and_capped() {
        let mut d = DirBuf::new(80);
        assert!(d.push(2, 1, NodeKind::File, b"a"));
        assert!(d.push(3, 2, NodeKind::Dir, b"twenty-chars-long-nm")); // 24 + 20 = 44 -> 48
        assert!(!d.push(4, 3, NodeKind::File, b"x")); // 32 + 48 + 32 > 80
        let b = d.into_bytes();
        assert_eq!(b.len(), 32 + 48);
        assert_eq!(u32_at(&b, 20), Some(8)); // DT_REG
        assert_eq!(u32_at(&b, 32 + 20), Some(4)); // DT_DIR
    }

    /// xorshift64*: a fixed seed makes a failure reproducible with no dependency.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn bytes(&mut self, max: usize) -> Vec<u8> {
            let len = self.next() as usize % (max + 1);
            // Zero-heavy, as real headers are, so NUL-terminated names turn up.
            (0..len)
                .map(|_| match self.next() % 4 {
                    0 => 0,
                    _ => self.next() as u8,
                })
                .collect()
        }
    }

    /// Cases per property: a bounded run, a fraction of a second.
    const CASES: usize = 20_000;

    #[test]
    fn fuzz_header_and_parse_never_panic_on_arbitrary_bytes() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for _ in 0..CASES {
            let mut buf = rng.bytes(IN_HEADER + 96);
            // Half the time make the length field honest so parsing goes on.
            if rng.next().is_multiple_of(2) && buf.len() >= 4 {
                let len = buf.len() as u32;
                buf[..4].copy_from_slice(&len.to_le_bytes());
            }
            // Mostly opcodes the adapter knows, otherwise any.
            if buf.len() >= 8 && !rng.next().is_multiple_of(4) {
                let op = (rng.next() % 50) as u32;
                buf[4..8].copy_from_slice(&op.to_le_bytes());
            }
            let Some(h) = header(&buf) else { continue };
            assert_eq!(buf.len() as u32, u32_at(&buf, 0).expect("len"));
            let body = buf.get(IN_HEADER..).unwrap_or(&[]);
            let _ = parse(h, body);
        }
    }

    #[test]
    fn fuzz_a_header_needs_exactly_its_stated_length() {
        let mut rng = Rng(7);
        for _ in 0..CASES {
            let mut buf = rng.bytes(64);
            if buf.len() < IN_HEADER {
                buf.resize(IN_HEADER, 0);
            }
            let stated = rng.next() as u32 % 128;
            buf[..4].copy_from_slice(&stated.to_le_bytes());
            assert_eq!(header(&buf).is_some(), stated as usize == buf.len());
        }
    }

    #[test]
    fn fuzz_names_split_on_the_first_nuls_and_nothing_else() {
        let mut rng = Rng(11);
        for _ in 0..CASES {
            let body = rng.bytes(40);
            let Some((first, second)) = names(&body) else {
                assert!(!body.contains(&0), "a NUL means a first name");
                continue;
            };
            assert!(!first.contains(&0));
            assert_eq!(first, &body[..first.len()]);
            assert_eq!(body[first.len()], 0);
            if let Some(second) = second {
                assert!(!second.contains(&0));
                assert_eq!(
                    second,
                    &body[first.len() + 1..first.len() + 1 + second.len()]
                );
            }
        }
    }

    #[test]
    fn fuzz_name_requests_round_trip_and_truncation_is_refused() {
        let mut rng = Rng(13);
        for _ in 0..CASES {
            let name: Vec<u8> = rng.bytes(24).into_iter().filter(|&b| b != 0).collect();
            let mut body = name.clone();
            body.push(0);
            assert_eq!(parsed(LOOKUP, &body), Some(Request::Lookup { name: &name }));
            assert_eq!(parsed(UNLINK, &body), Some(Request::Unlink { name: &name }));
            assert_eq!(parsed(RMDIR, &body), Some(Request::Rmdir { name: &name }));
            // Without its terminator a name request is malformed, never a short name.
            assert_eq!(parsed(LOOKUP, &name), None);

            let mut mkdir = vec![0; 8];
            mkdir.extend_from_slice(&body);
            assert_eq!(parsed(MKDIR, &mkdir), Some(Request::Mkdir { name: &name }));

            let new_name: Vec<u8> = rng.bytes(24).into_iter().filter(|&b| b != 0).collect();
            let mut rename = (rng.next()).to_le_bytes().to_vec();
            rename.extend_from_slice(&body);
            rename.extend_from_slice(&new_name);
            rename.push(0);
            let Some(Request::Rename {
                name: a,
                new_name: b,
                flags: 0,
                ..
            }) = parsed(RENAME, &rename)
            else {
                panic!("rename of {name:?} to {new_name:?}");
            };
            assert_eq!((a, b), (&name[..], &new_name[..]));
        }
    }

    #[test]
    fn fuzz_write_data_is_exactly_the_stated_size_or_refused() {
        let mut rng = Rng(17);
        for _ in 0..CASES {
            let data = rng.bytes(48);
            let stated = if rng.next().is_multiple_of(2) {
                data.len() as u32
            } else {
                // Includes sizes that overflow `40 + size` on a 32-bit usize.
                rng.next() as u32
            };
            let mut body = vec![0u8; 40];
            body[16..20].copy_from_slice(&stated.to_le_bytes());
            body.extend_from_slice(&data);
            match parsed(WRITE, &body) {
                Some(Request::Write { data: got, .. }) => {
                    assert_eq!(got.len(), stated as usize);
                    assert_eq!(got, &data[..got.len()]);
                }
                None => assert!(stated as usize > data.len()),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn fuzz_batch_forget_count_cannot_outrun_the_body() {
        let mut rng = Rng(19);
        for _ in 0..CASES {
            let entries = rng.next() as usize % 4;
            let stated = if rng.next().is_multiple_of(2) {
                entries as u32
            } else {
                rng.next() as u32 // up to u32::MAX: must fail fast, not allocate
            };
            let mut body = vec![0u8; 8];
            body[..4].copy_from_slice(&stated.to_le_bytes());
            body.extend((0..entries * 16).map(|_| rng.next() as u8));
            match parsed(BATCH_FORGET, &body) {
                Some(Request::BatchForget(v)) => assert_eq!(v.len(), stated as usize),
                None => assert!(stated as usize > entries),
                other => panic!("{other:?}"),
            }
        }
    }
}
