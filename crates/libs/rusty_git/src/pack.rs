//! Reading objects out of packfiles, and finding them through
//! `objects/info/alternates`.
//!
//! Read-only: a `.idx` (version 2) maps an object id to an offset in its
//! `.pack`; an entry there is a whole object or an OFS/REF delta against
//! another entry of the same pack. Every read is bounded: the caller's byte
//! budget caps each inflated entry and each delta result, a delta chain is cut
//! off at [`MAX_DELTA_DEPTH`], and a packed object is accepted only if it
//! hashes to the id it was asked for.
//!
//! A lookup is also bounded in total, by a [`Budget`]: bytes read from disk,
//! bytes inflated or built across a whole delta chain, files opened, and the
//! number of alternates and packs visited. Running out is [`Fail::Limit`], a
//! refusal rather than a partial answer. An index is never loaded whole: its
//! fanout is read, then a binary search reads a few bytes a probe.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::fs::{Fs, Std};
use crate::objects::ObjectKind;
use crate::sha1::SHA1_DIGEST_LEN;
use crate::zlib::{self, ZlibError};

/// Longest delta chain followed (git's own default `pack.depth` is 50).
pub const MAX_DELTA_DEPTH: u32 = 64;
/// Deepest `alternates` nesting followed (git's own limit).
const MAX_ALTERNATE_DEPTH: u32 = 5;

/// Most `objects` directories (this one and its alternates) one lookup visits.
const MAX_DIRS: usize = 16;
/// Most `.idx` files taken from one `pack` directory.
const MAX_PACKS: usize = 1024;
/// Most directory entries looked at in one `pack` directory.
const MAX_PACK_DIR_ENTRIES: usize = 8192;
/// Most files one lookup opens.
const MAX_OPENS: u32 = 4096;
/// Largest `info/alternates` file read.
const MAX_ALTERNATES_BYTES: u64 = 64 * 1024;
/// Floor for a lookup's input budget, so a tiny object budget still lets an
/// index header be read.
const MIN_INPUT: u64 = 1 << 20;

const IDX_MAGIC: [u8; 4] = [0xff, 0x74, 0x4f, 0x63];
const FANOUT: usize = 8;
const SHA_TABLE: usize = FANOUT + 256 * 4;

/// Why a packed read failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// The pack or index is damaged, or the entry is malformed.
    Corrupt,
    /// The object, or a delta result, is over the byte budget.
    TooLarge,
    /// The lookup used up its [`Budget`] (input, work, files or directories).
    Limit,
    /// The file could not be read.
    Io(String),
}

/// What one read may spend, and where its files come from. Sized from the
/// caller's per-object budget, so a larger object budget buys proportionally
/// more work, never unlimited work. One `Budget` may be shared by many object
/// reads (see [`Budget::shared`]), so a walk over many objects spends one
/// total, not one total each.
pub struct Budget<'a> {
    fs: &'a dyn Fs,
    input: u64,
    work: u64,
    opens: u32,
    until: Option<Instant>,
}

impl Budget<'static> {
    /// A budget for an object that may inflate to `max_inflated` bytes on the
    /// ordinary file system: four times that in bytes read, eight times in
    /// bytes inflated or built.
    pub fn new(max_inflated: usize) -> Self {
        let m = max_inflated as u64;
        Budget {
            fs: &Std,
            input: m.saturating_mul(4).max(MIN_INPUT),
            work: m.saturating_mul(8),
            opens: 0,
            until: None,
        }
    }
}

impl<'a> Budget<'a> {
    /// A budget over `fs` for a whole walk: `input` bytes read and `work`
    /// bytes inflated or built in all, and every step refused after `until`.
    /// The count of files opened is [`MAX_OPENS`] as always.
    pub fn shared(fs: &'a dyn Fs, input: u64, work: u64, until: Instant) -> Self {
        Budget {
            fs,
            input,
            work,
            opens: 0,
            until: Some(until),
        }
    }

    /// The file system this budget reads through.
    pub fn fs(&self) -> &'a dyn Fs {
        self.fs
    }

    fn timely(&self) -> Result<(), Fail> {
        match self.until {
            Some(t) if Instant::now() > t => Err(Fail::Limit),
            _ => Ok(()),
        }
    }

    fn input(&mut self, n: usize) -> Result<(), Fail> {
        self.timely()?;
        self.input = self.input.checked_sub(n as u64).ok_or(Fail::Limit)?;
        Ok(())
    }

    fn work(&mut self, n: usize) -> Result<(), Fail> {
        self.timely()?;
        self.work = self.work.checked_sub(n as u64).ok_or(Fail::Limit)?;
        Ok(())
    }

    fn open(&mut self) -> Result<(), Fail> {
        self.timely()?;
        if self.opens >= MAX_OPENS {
            return Err(Fail::Limit);
        }
        self.opens += 1;
        Ok(())
    }
}

/// Reads a whole file of at most `cap` bytes. `None` if it cannot be opened
/// (absent); a longer file is [`Fail::Limit`], read no further than `cap`.
pub fn read_capped(
    path: &Path,
    cap: u64,
    budget: &mut Budget<'_>,
) -> Result<Option<Vec<u8>>, Fail> {
    let Ok(file) = budget.fs.open(path) else {
        return Ok(None);
    };
    budget.open()?;
    let mut buf = Vec::new();
    file.take(cap.saturating_add(1)).read_to_end(&mut buf)?;
    if buf.len() as u64 > cap {
        return Err(Fail::Limit);
    }
    budget.input(buf.len())?;
    Ok(Some(buf))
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

/// One pack, named by its `.idx`. Nothing is read until a lookup asks.
pub(crate) struct Pack {
    idx: PathBuf,
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Reads exactly `buf.len()` bytes at `at`, charged to the budget. A short
/// file is corrupt.
fn read_exact_at(
    file: &mut File,
    at: u64,
    buf: &mut [u8],
    budget: &mut Budget<'_>,
) -> Result<(), Fail> {
    budget.input(buf.len())?;
    file.seek(SeekFrom::Start(at))?;
    file.read_exact(buf).map_err(|e| match e.kind() {
        std::io::ErrorKind::UnexpectedEof => Fail::Corrupt,
        _ => Fail::Io(e.to_string()),
    })
}

impl Pack {
    fn pack_path(&self) -> PathBuf {
        self.idx.with_extension("pack")
    }

    /// The offset of `oid` in the pack, if the pack has it. Reads the fanout,
    /// then a few bytes a probe, never the whole index.
    fn find(
        &self,
        oid: &[u8; SHA1_DIGEST_LEN],
        budget: &mut Budget<'_>,
    ) -> Result<Option<u64>, Fail> {
        let mut file = budget.fs.open(&self.idx)?;
        budget.open()?;
        let mut head = [0u8; SHA_TABLE];
        read_exact_at(&mut file, 0, &mut head, budget)?;
        if head[..4] != IDX_MAGIC || be32(&head, 4) != Some(2) {
            return Err(Fail::Corrupt);
        }
        let fan = |i: usize| be32(&head, FANOUT + i * 4).map(|v| v as usize);
        let count = fan(255).ok_or(Fail::Corrupt)?;
        // Header, fanout, shas, crcs, 32-bit offsets, and the two checksums.
        let fixed = (SHA_TABLE as u64)
            .checked_add(
                (count as u64)
                    .checked_mul(SHA1_DIGEST_LEN as u64 + 8)
                    .ok_or(Fail::Corrupt)?,
            )
            .and_then(|n| n.checked_add(2 * SHA1_DIGEST_LEN as u64))
            .ok_or(Fail::Corrupt)?;
        if file.metadata()?.len() < fixed {
            return Err(Fail::Corrupt);
        }
        let first = usize::from(oid[0]);
        let mut lo = if first == 0 {
            0
        } else {
            fan(first - 1).ok_or(Fail::Corrupt)?
        };
        let mut hi = fan(first).ok_or(Fail::Corrupt)?;
        if lo > hi || hi > count {
            return Err(Fail::Corrupt);
        }
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let mut sha = [0u8; SHA1_DIGEST_LEN];
            let at = (SHA_TABLE + mid * SHA1_DIGEST_LEN) as u64;
            read_exact_at(&mut file, at, &mut sha, budget)?;
            match sha.cmp(oid) {
                std::cmp::Ordering::Equal => {
                    return offset(&mut file, count, mid, budget).map(Some);
                }
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        Ok(None)
    }

    /// Reads the object at `oid` if this pack has it.
    pub(crate) fn read(
        &self,
        oid: &[u8; SHA1_DIGEST_LEN],
        max: usize,
        budget: &mut Budget<'_>,
    ) -> Result<Option<(ObjectKind, Vec<u8>)>, Fail> {
        let Some(at) = self.find(oid, budget)? else {
            return Ok(None);
        };
        let mut file = budget.fs.open(&self.pack_path())?;
        budget.open()?;
        entry(self, &mut file, at, max, 0, budget).map(Some)
    }
}

/// The pack offset of the `i`th object of an index of `count` objects.
fn offset(file: &mut File, count: usize, i: usize, budget: &mut Budget<'_>) -> Result<u64, Fail> {
    let mut small = [0u8; 4];
    let at = SHA_TABLE + count * (SHA1_DIGEST_LEN + 4) + i * 4;
    read_exact_at(file, at as u64, &mut small, budget)?;
    let small = u32::from_be_bytes(small);
    if small & 0x8000_0000 == 0 {
        return Ok(u64::from(small));
    }
    let big = SHA_TABLE + count * (SHA1_DIGEST_LEN + 8) + (small & 0x7fff_ffff) as usize * 8;
    let mut wide = [0u8; 8];
    read_exact_at(file, big as u64, &mut wide, budget)?;
    Ok(u64::from_be_bytes(wide))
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

fn read_at(file: &mut File, at: u64, len: usize, budget: &mut Budget<'_>) -> Result<Vec<u8>, Fail> {
    file.seek(SeekFrom::Start(at))?;
    let mut buf = Vec::new();
    file.take(len as u64).read_to_end(&mut buf)?;
    budget.input(buf.len())?;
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
    budget: &mut Budget<'_>,
) -> Result<(ObjectKind, Vec<u8>), Fail> {
    if depth > MAX_DELTA_DEPTH {
        return Err(Fail::Corrupt);
    }
    // Header: type and size in a varint, then an OFS offset or a REF id.
    let head = read_at(file, offset, 32, budget)?;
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
            Some(pack.find(&id, budget)?.ok_or(Fail::Corrupt)?)
        }
        _ => None,
    };

    // Zlib's worst case grows a stored stream by 5 bytes a 64 KiB, plus the
    // header and trailer; a quarter and a little extra is far above that.
    let window = size.saturating_add(size / 4).saturating_add(256);
    let data = read_at(file, offset + at as u64, window, budget)?;
    budget.work(size)?;
    let (inflated, _) = zlib::decompress_prefix(&data, size)?;
    if inflated.len() != size {
        return Err(Fail::Corrupt);
    }

    match base {
        None => Ok((kind_of(code).ok_or(Fail::Corrupt)?, inflated)),
        Some(base_offset) => {
            let (kind, base_data) = entry(pack, file, base_offset, max, depth + 1, budget)?;
            let built = apply_delta(&base_data, &inflated, max)?;
            budget.work(built.len())?;
            Ok((kind, built))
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
/// `info/alternates` names, and theirs, to [`MAX_ALTERNATE_DEPTH`] levels and
/// [`MAX_DIRS`] directories. More than that is [`Fail::Limit`].
pub(crate) fn object_dirs(
    objects_dir: &Path,
    budget: &mut Budget<'_>,
) -> Result<Vec<PathBuf>, Fail> {
    let fs = budget.fs;
    let canon = |p: &Path| fs.identity(p);
    let mut dirs = vec![objects_dir.to_path_buf()];
    let mut seen = vec![canon(objects_dir)];
    let mut frontier = vec![objects_dir.to_path_buf()];
    for _ in 0..MAX_ALTERNATE_DEPTH {
        let mut next = Vec::new();
        for dir in &frontier {
            for alt in alternates(dir, budget)? {
                let real = canon(&alt);
                if seen.contains(&real) {
                    continue;
                }
                seen.push(real);
                if dirs.len() >= MAX_DIRS {
                    return Err(Fail::Limit);
                }
                dirs.push(alt.clone());
                next.push(alt);
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    Ok(dirs)
}

/// The directories one `objects/info/alternates` file lists. A relative path
/// is taken from the `objects` directory; blank lines and `#` comments are
/// skipped. A line starting with `"` is a C-style quoted path, as git reads
/// it (see [`unquote`]); a malformed one is [`Fail::Corrupt`], never skipped.
fn alternates(objects_dir: &Path, budget: &mut Budget<'_>) -> Result<Vec<PathBuf>, Fail> {
    let path = objects_dir.join("info").join("alternates");
    let Some(bytes) = read_capped(&path, MAX_ALTERNATES_BYTES, budget)? else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for line in bytes.split(|&b| b == b'\n') {
        let line = line.trim_ascii();
        if line.is_empty() || line[0] == b'#' {
            continue;
        }
        let raw = if line[0] == b'"' {
            unquote(line).ok_or(Fail::Corrupt)?
        } else {
            line.to_vec()
        };
        out.push(objects_dir.join(path_from(raw)?));
    }
    Ok(out)
}

#[cfg(unix)]
fn path_from(raw: Vec<u8>) -> Result<PathBuf, Fail> {
    use std::os::unix::ffi::OsStringExt;
    Ok(PathBuf::from(std::ffi::OsString::from_vec(raw)))
}

#[cfg(not(unix))]
fn path_from(raw: Vec<u8>) -> Result<PathBuf, Fail> {
    String::from_utf8(raw)
        .map(PathBuf::from)
        .map_err(|_| Fail::Corrupt)
}

/// Decodes one C-style quoted string (`"..."`) the way git does: the escapes
/// `\a \b \f \n \r \t \v \\ \"` and three-digit octal `\ooo` (up to `\377`).
/// Only whitespace may follow the closing quote. `None` for an unterminated
/// string, an unknown escape, a NUL, or trailing text.
fn unquote(line: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 1;
    loop {
        let c = *line.get(i)?;
        i += 1;
        match c {
            b'"' => {
                return line[i..].iter().all(u8::is_ascii_whitespace).then_some(out);
            }
            b'\\' => {
                let e = *line.get(i)?;
                i += 1;
                out.push(match e {
                    b'a' => 7,
                    b'b' => 8,
                    b'f' => 12,
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    b'v' => 11,
                    b'\\' | b'"' => e,
                    b'0'..=b'3' => {
                        let rest = line.get(i..i + 2)?;
                        if !rest.iter().all(|d| (b'0'..=b'7').contains(d)) {
                            return None;
                        }
                        i += 2;
                        let v = (e - b'0') * 64 + (rest[0] - b'0') * 8 + (rest[1] - b'0');
                        if v == 0 {
                            return None;
                        }
                        v
                    }
                    _ => return None,
                });
            }
            _ => out.push(c),
        }
    }
}

/// The packs in `objects_dir/pack`, in name order. Only names are listed;
/// no index is opened. More than [`MAX_PACKS`] packs, or a directory with
/// more than [`MAX_PACK_DIR_ENTRIES`] entries, is [`Fail::Limit`].
pub(crate) fn packs(objects_dir: &Path, budget: &Budget<'_>) -> Result<Vec<Pack>, Fail> {
    let Ok(read) = budget
        .fs
        .list(&objects_dir.join("pack"), MAX_PACK_DIR_ENTRIES)
    else {
        return Ok(Vec::new());
    };
    if read.len() > MAX_PACK_DIR_ENTRIES {
        return Err(Fail::Limit);
    }
    let mut idx: Vec<PathBuf> = Vec::new();
    for path in read {
        if path.extension().is_some_and(|x| x == "idx") {
            if idx.len() >= MAX_PACKS {
                return Err(Fail::Limit);
            }
            idx.push(path);
        }
    }
    idx.sort();
    Ok(idx.into_iter().map(|idx| Pack { idx }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
            object_dirs(&objects, &mut Budget::new(1 << 20)),
            Ok(vec![
                objects.clone(),
                objects.join("../other/objects"),
                objects.join("quoted")
            ])
        );
        let _ = fs::remove_dir_all(&dir);
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rusty_git_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_budget_runs_out_with_a_limit_not_a_partial_read() {
        let mut b = Budget::new(0);
        assert_eq!(b.work(1), Err(Fail::Limit));
        assert_eq!(b.input(MIN_INPUT as usize + 1), Err(Fail::Limit));
        let mut b = Budget::new(10);
        assert_eq!(b.work(80), Ok(()));
        assert_eq!(b.work(1), Err(Fail::Limit));
    }

    #[test]
    fn opens_are_counted() {
        let mut b = Budget::new(0);
        for _ in 0..MAX_OPENS {
            assert_eq!(b.open(), Ok(()));
        }
        assert_eq!(b.open(), Err(Fail::Limit));
    }

    #[test]
    fn a_file_over_its_cap_is_refused_not_truncated() {
        let dir = scratch("capped");
        let f = dir.join("f");
        fs::write(&f, [7u8; 10]).unwrap();
        let mut b = Budget::new(1 << 20);
        assert_eq!(read_capped(&f, 10, &mut b), Ok(Some(vec![7; 10])));
        assert_eq!(read_capped(&f, 9, &mut b), Err(Fail::Limit));
        assert_eq!(read_capped(&dir.join("absent"), 9, &mut b), Ok(None));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_alternates_chain_wider_than_the_cap_is_a_limit() {
        let dir = scratch("alt_wide");
        let objects = dir.join("objects");
        fs::create_dir_all(objects.join("info")).unwrap();
        let list: String = (0..MAX_DIRS)
            .map(|i| format!("../d{i}/objects\n"))
            .collect();
        fs::write(objects.join("info/alternates"), list).unwrap();
        let mut b = Budget::new(1 << 20);
        assert_eq!(object_dirs(&objects, &mut b), Err(Fail::Limit));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cyclic_alternate_is_visited_once() {
        let dir = scratch("alt_cycle");
        let objects = dir.join("objects");
        fs::create_dir_all(objects.join("info")).unwrap();
        fs::write(objects.join("info/alternates"), ".\n").unwrap();
        let mut b = Budget::new(1 << 20);
        assert_eq!(object_dirs(&objects, &mut b).unwrap().len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pack_names_are_listed_without_opening_an_index() {
        let dir = scratch("lazy");
        let pack = dir.join("pack");
        fs::create_dir_all(&pack).unwrap();
        // Not a valid index: listing must not look inside.
        fs::write(pack.join("a.idx"), b"junk").unwrap();
        fs::write(pack.join("a.pack"), b"junk").unwrap();
        assert_eq!(packs(&dir, &Budget::new(1 << 20)).unwrap().len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quoted_paths_decode_like_gits_c_style_quoting() {
        assert_eq!(unquote(b"\"a b\""), Some(b"a b".to_vec()));
        assert_eq!(unquote(b"\"a\\040b\" "), Some(b"a b".to_vec()));
        assert_eq!(
            unquote(b"\"t\\tn\\n\\\\q\\\"\""),
            Some(b"t\tn\n\\q\"".to_vec())
        );
        assert_eq!(unquote(b"\"\\303\\251\""), Some("é".as_bytes().to_vec()));
        // Unterminated, unknown escape, short octal, NUL, trailing text.
        for bad in [
            &b"\"abc"[..],
            b"\"\\q\"",
            b"\"\\04\"",
            b"\"\\000\"",
            b"\"a\"b",
        ] {
            assert_eq!(unquote(bad), None, "{:?}", String::from_utf8_lossy(bad));
        }
    }

    #[test]
    fn a_malformed_quoted_alternate_is_an_error_not_a_skip() {
        let dir = scratch("alt_bad_quote");
        let objects = dir.join("objects");
        fs::create_dir_all(objects.join("info")).unwrap();
        fs::write(objects.join("info/alternates"), "\"unterminated\n").unwrap();
        let mut b = Budget::new(1 << 20);
        assert_eq!(object_dirs(&objects, &mut b), Err(Fail::Corrupt));
        let _ = fs::remove_dir_all(&dir);
    }
}
