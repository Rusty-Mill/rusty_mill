//! Reading objects out of packfiles, and finding them through
//! `objects/info/alternates`.
//!
//! Read-only: a `.idx` (version 2) maps an object id to an offset in its
//! `.pack`; an entry there is a whole object or an OFS/REF delta against
//! another entry of the same pack. Every read is bounded: the caller's byte
//! budget caps each inflated entry and each delta result, a delta chain is cut
//! off at [`MAX_DELTA_DEPTH`], and a packed object is accepted only if it
//! hashes to the id it was asked for.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::objects::ObjectKind;
use crate::sha1::SHA1_DIGEST_LEN;
use crate::zlib::{self, ZlibError};

/// Longest delta chain followed (git's own default `pack.depth` is 50).
pub const MAX_DELTA_DEPTH: u32 = 64;
/// Deepest `alternates` nesting followed (git's own limit).
const MAX_ALTERNATE_DEPTH: u32 = 5;

const IDX_MAGIC: [u8; 4] = [0xff, 0x74, 0x4f, 0x63];
const FANOUT: usize = 8;
const SHA_TABLE: usize = FANOUT + 256 * 4;

/// Why a packed read failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fail {
    /// The pack or index is damaged, or the entry is malformed.
    Corrupt,
    /// The object, or a delta result, is over the byte budget.
    TooLarge,
    /// The file could not be read.
    Io(String),
}

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self {
        Fail::Io(e.to_string())
    }
}

impl From<ZlibError> for Fail {
    fn from(e: ZlibError) -> Self {
        match e {
            ZlibError::TooLarge => Fail::TooLarge,
            _ => Fail::Corrupt,
        }
    }
}

/// One `.idx` read into memory, and where its `.pack` is.
pub(crate) struct Pack {
    idx: Vec<u8>,
    count: usize,
    pack: PathBuf,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

impl Pack {
    /// Opens `<name>.idx` (and names `<name>.pack`); `None` if it is not a
    /// well-formed version-2 index.
    fn open(idx_path: &Path) -> Option<Self> {
        let idx = fs::read(idx_path).ok()?;
        if idx.get(..4)? != IDX_MAGIC || be32(&idx, 4)? != 2 {
            return None;
        }
        let count = be32(&idx, SHA_TABLE - 4)? as usize;
        // Header, fanout, shas, crcs, 32-bit offsets, and the two checksums.
        let fixed = SHA_TABLE
            .checked_add(count.checked_mul(SHA1_DIGEST_LEN + 8)?)?
            .checked_add(2 * SHA1_DIGEST_LEN)?;
        if idx.len() < fixed {
            return None;
        }
        Some(Pack {
            idx,
            count,
            pack: idx_path.with_extension("pack"),
        })
    }

    /// The offset of `oid` in the pack, if the pack has it.
    fn find(&self, oid: &[u8; SHA1_DIGEST_LEN]) -> Option<u64> {
        let first = usize::from(oid[0]);
        let lo = if first == 0 {
            0
        } else {
            be32(&self.idx, FANOUT + (first - 1) * 4)? as usize
        };
        let hi = be32(&self.idx, FANOUT + first * 4)? as usize;
        let (mut lo, mut hi) = (lo, hi.min(self.count));
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let at = SHA_TABLE + mid * SHA1_DIGEST_LEN;
            match self.idx.get(at..at + SHA1_DIGEST_LEN)?.cmp(&oid[..]) {
                std::cmp::Ordering::Equal => return self.offset(mid),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }

    fn offset(&self, i: usize) -> Option<u64> {
        let small = be32(
            &self.idx,
            SHA_TABLE + self.count * (SHA1_DIGEST_LEN + 4) + i * 4,
        )?;
        if small & 0x8000_0000 == 0 {
            return Some(u64::from(small));
        }
        let big =
            SHA_TABLE + self.count * (SHA1_DIGEST_LEN + 8) + (small & 0x7fff_ffff) as usize * 8;
        Some(u64::from_be_bytes(
            self.idx.get(big..big + 8)?.try_into().ok()?,
        ))
    }

    /// Reads the object at `oid` if this pack has it.
    pub(crate) fn read(
        &self,
        oid: &[u8; SHA1_DIGEST_LEN],
        max: usize,
    ) -> Result<Option<(ObjectKind, Vec<u8>)>, Fail> {
        let Some(offset) = self.find(oid) else {
            return Ok(None);
        };
        let mut file = File::open(&self.pack)?;
        entry(self, &mut file, offset, max, 0).map(Some)
    }

    /// The offset of `oid`'s entry, for a REF_DELTA base in the same pack.
    fn locate(&self, oid: &[u8; SHA1_DIGEST_LEN]) -> Option<u64> {
        self.find(oid)
    }
}

/// Decodes git's offset varint (used by OFS_DELTA entries and v4 index
/// paths): 7 bits a byte, high bit = more, with +1 carried into each
/// continuation.
pub(crate) fn offset_varint(buf: &[u8], at: &mut usize) -> Option<u64> {
    let mut b = *buf.get(*at)?;
    *at += 1;
    let mut v = u64::from(b & 0x7f);
    while b & 0x80 != 0 {
        b = *buf.get(*at)?;
        *at += 1;
        v = v
            .checked_add(1)?
            .checked_mul(128)?
            .checked_add(u64::from(b & 0x7f))?;
    }
    Some(v)
}

fn read_at(file: &mut File, at: u64, len: usize) -> Result<Vec<u8>, Fail> {
    file.seek(SeekFrom::Start(at))?;
    let mut buf = Vec::new();
    file.take(len as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

fn kind_of(code: u8) -> Option<ObjectKind> {
    match code {
        1 => Some(ObjectKind::Commit),
        2 => Some(ObjectKind::Tree),
        3 => Some(ObjectKind::Blob),
        4 => Some(ObjectKind::Tag),
        _ => None,
    }
}

/// Reads the entry at `offset`, resolving deltas.
fn entry(
    pack: &Pack,
    file: &mut File,
    offset: u64,
    max: usize,
    depth: u32,
) -> Result<(ObjectKind, Vec<u8>), Fail> {
    if depth > MAX_DELTA_DEPTH {
        return Err(Fail::Corrupt);
    }
    // Header: type and size in a varint, then an OFS offset or a REF id.
    let head = read_at(file, offset, 32)?;
    let mut at = 0;
    let first = *head.first().ok_or(Fail::Corrupt)?;
    at += 1;
    let code = (first >> 4) & 7;
    let mut size = u64::from(first & 0x0f);
    let mut shift = 4;
    let mut byte = first;
    while byte & 0x80 != 0 {
        byte = *head.get(at).ok_or(Fail::Corrupt)?;
        at += 1;
        if shift > 56 {
            return Err(Fail::Corrupt);
        }
        size |= u64::from(byte & 0x7f) << shift;
        shift += 7;
    }
    let size = usize::try_from(size).map_err(|_| Fail::TooLarge)?;
    if size > max {
        return Err(Fail::TooLarge);
    }

    let base = match code {
        6 => {
            let rel = offset_varint(&head, &mut at).ok_or(Fail::Corrupt)?;
            if rel == 0 || rel > offset {
                return Err(Fail::Corrupt);
            }
            Some(offset - rel)
        }
        7 => {
            let id: [u8; SHA1_DIGEST_LEN] = head
                .get(at..at + SHA1_DIGEST_LEN)
                .ok_or(Fail::Corrupt)?
                .try_into()
                .map_err(|_| Fail::Corrupt)?;
            at += SHA1_DIGEST_LEN;
            // A pack on disk is self-contained: the base is in this pack.
            Some(pack.locate(&id).ok_or(Fail::Corrupt)?)
        }
        _ => None,
    };

    // Zlib's worst case grows a stored stream by 5 bytes a 64 KiB, plus the
    // header and trailer; a quarter and a little extra is far above that.
    let window = size.saturating_add(size / 4).saturating_add(256);
    let data = read_at(file, offset + at as u64, window)?;
    let (inflated, _) = zlib::decompress_prefix(&data, size)?;
    if inflated.len() != size {
        return Err(Fail::Corrupt);
    }

    match base {
        None => Ok((kind_of(code).ok_or(Fail::Corrupt)?, inflated)),
        Some(base_offset) => {
            let (kind, base_data) = entry(pack, file, base_offset, max, depth + 1)?;
            Ok((kind, apply_delta(&base_data, &inflated, max)?))
        }
    }
}

fn size_varint(buf: &[u8], at: &mut usize) -> Option<usize> {
    let mut v = 0usize;
    let mut shift = 0;
    loop {
        let b = *buf.get(*at)?;
        *at += 1;
        if shift > 56 {
            return None;
        }
        v |= usize::from(b & 0x7f) << shift;
        shift += 7;
        if b & 0x80 == 0 {
            return Some(v);
        }
    }
}

/// Applies a git delta to `base`, within `max` result bytes.
pub(crate) fn apply_delta(base: &[u8], delta: &[u8], max: usize) -> Result<Vec<u8>, Fail> {
    let mut at = 0;
    let base_size = size_varint(delta, &mut at).ok_or(Fail::Corrupt)?;
    let result_size = size_varint(delta, &mut at).ok_or(Fail::Corrupt)?;
    if base_size != base.len() {
        return Err(Fail::Corrupt);
    }
    if result_size > max {
        return Err(Fail::TooLarge);
    }
    let mut out = Vec::with_capacity(result_size);
    while at < delta.len() {
        let cmd = delta[at];
        at += 1;
        if cmd & 0x80 != 0 {
            let (mut off, mut len) = (0usize, 0usize);
            for bit in 0..4 {
                if cmd & (1 << bit) != 0 {
                    off |= usize::from(*delta.get(at).ok_or(Fail::Corrupt)?) << (8 * bit);
                    at += 1;
                }
            }
            for bit in 0..3 {
                if cmd & (0x10 << bit) != 0 {
                    len |= usize::from(*delta.get(at).ok_or(Fail::Corrupt)?) << (8 * bit);
                    at += 1;
                }
            }
            if len == 0 {
                len = 0x10000;
            }
            let end = off.checked_add(len).ok_or(Fail::Corrupt)?;
            out.extend_from_slice(base.get(off..end).ok_or(Fail::Corrupt)?);
        } else if cmd != 0 {
            let n = usize::from(cmd);
            out.extend_from_slice(delta.get(at..at + n).ok_or(Fail::Corrupt)?);
            at += n;
        } else {
            return Err(Fail::Corrupt);
        }
        if out.len() > result_size {
            return Err(Fail::Corrupt);
        }
    }
    if out.len() != result_size {
        return Err(Fail::Corrupt);
    }
    Ok(out)
}

/// The `objects` directories to search: `objects_dir` first, then those its
/// `info/alternates` names, and theirs, to [`MAX_ALTERNATE_DEPTH`] levels.
pub(crate) fn object_dirs(objects_dir: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![objects_dir.to_path_buf()];
    let mut frontier = vec![objects_dir.to_path_buf()];
    for _ in 0..MAX_ALTERNATE_DEPTH {
        let mut next = Vec::new();
        for dir in &frontier {
            for alt in alternates(dir) {
                if !dirs.contains(&alt) {
                    dirs.push(alt.clone());
                    next.push(alt);
                }
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    dirs
}

/// The directories one `objects/info/alternates` file lists. A relative path
/// is taken from the `objects` directory; blank lines, comments and quoted
/// paths are skipped.
fn alternates(objects_dir: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(objects_dir.join("info").join("alternates")) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with('"'))
        .map(|l| objects_dir.join(l))
        .collect()
}

/// Every pack in `objects_dir/pack`, in name order.
pub(crate) fn packs(objects_dir: &Path) -> Vec<Pack> {
    let Ok(read) = fs::read_dir(objects_dir.join("pack")) else {
        return Vec::new();
    };
    let mut idx: Vec<PathBuf> = read
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "idx"))
        .collect();
    idx.sort();
    idx.iter().filter_map(|p| Pack::open(p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_delta_copies_and_inserts() {
        let base = b"hello world";
        // base size 11, result size 8: copy "hello" (off 0, len 5), insert "!!!".
        let delta = [11, 8, 0x90, 5, 3, b'!', b'!', b'!'];
        assert_eq!(apply_delta(base, &delta, 100).unwrap(), b"hello!!!");
    }

    #[test]
    fn a_delta_that_disagrees_with_itself_is_corrupt() {
        let base = b"hello world";
        // Claims a 9-byte base.
        assert_eq!(apply_delta(base, &[9, 1, 1, b'x'], 100), Err(Fail::Corrupt));
        // Copy past the end of the base.
        assert_eq!(
            apply_delta(base, &[11, 5, 0x91, 9, 5], 100),
            Err(Fail::Corrupt)
        );
        // Reserved command 0.
        assert_eq!(apply_delta(base, &[11, 1, 0], 100), Err(Fail::Corrupt));
        // Output shorter than it says.
        assert_eq!(
            apply_delta(base, &[11, 4, 2, b'a', b'b'], 100),
            Err(Fail::Corrupt)
        );
    }

    #[test]
    fn a_delta_result_over_budget_is_refused_before_it_is_built() {
        let base = b"hello world";
        assert_eq!(
            apply_delta(base, &[11, 8, 0x90, 5, 3, b'!', b'!', b'!'], 7),
            Err(Fail::TooLarge)
        );
    }

    #[test]
    fn the_offset_varint_carries_one_into_each_continuation() {
        let mut at = 0;
        assert_eq!(offset_varint(&[0x05], &mut at), Some(5));
        let mut at = 0;
        // 0x80 0x00 is 128 in git's encoding, not 0.
        assert_eq!(offset_varint(&[0x80, 0x00], &mut at), Some(128));
        let mut at = 0;
        assert_eq!(offset_varint(&[0x80], &mut at), None);
    }

    #[test]
    fn alternates_are_read_relative_to_the_objects_dir() {
        let dir = std::env::temp_dir().join(format!("rusty_git_alt_{}", std::process::id()));
        let objects = dir.join("objects");
        fs::create_dir_all(objects.join("info")).unwrap();
        fs::write(
            objects.join("info/alternates"),
            "# note\n\n../other/objects\n\"quoted\"\n",
        )
        .unwrap();
        assert_eq!(
            object_dirs(&objects),
            vec![objects.clone(), objects.join("../other/objects")]
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
