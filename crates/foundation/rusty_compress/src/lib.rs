//! A sans-IO stream compression and decompression abstraction crate.
//!
//! [`decompress_deflate`] reads every RFC 1951 DEFLATE block type (stored,
//! fixed Huffman and dynamic Huffman), so it can read what real `zlib`, `gzip`
//! and `git` write. [`compress_deflate`] still emits only stored blocks. Gzip
//! and Zlib wrapper support is not implemented here (`rusty_git::zlib` wraps
//! the zlib framing for git objects).

use core::fmt;

/// Compression level preference.
///
/// This parameter currently has no effect: [`compress_deflate`] always emits
/// raw stored (uncompressed) DEFLATE blocks regardless of the selected level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompressionLevel {
    /// Fast compression (level 1). Currently unused.
    Fast,
    /// Default compression (level 6). Currently unused.
    #[default]
    Default,
    /// Best compression ratio (level 9). Currently unused.
    Best,
}

/// Compression error type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Decompression failed due to corrupted data.
    CorruptData,
    /// Input buffer was incomplete.
    TruncatedInput,
    /// The output would pass the caller's limit (see
    /// [`decompress_deflate_limited`]).
    OutputLimit,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::CorruptData => write!(f, "decompression failed: corrupt or invalid data"),
            Error::TruncatedInput => write!(f, "decompression failed: truncated input"),
            Error::OutputLimit => write!(f, "decompression stopped: output limit reached"),
        }
    }
}

impl std::error::Error for Error {}

/// Compress input slice `data` using RFC 1951 DEFLATE non-compressed (stored) block format.
///
/// `level` is currently ignored; only stored blocks are produced.
pub fn compress_deflate(data: &[u8], _level: CompressionLevel) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 5 + (data.len() / 65535) * 5);
    let mut offset = 0;

    while offset < data.len() {
        let chunk_len = core::cmp::min(data.len() - offset, 65535);
        let is_last = (offset + chunk_len) == data.len();

        // Header byte: BFINAL bit + BTYPE=00 (uncompressed)
        let header = if is_last { 0x01 } else { 0x00 };
        out.push(header);

        // 16-bit LEN (little-endian)
        let len_bytes = (chunk_len as u16).to_le_bytes();
        out.extend_from_slice(&len_bytes);

        // 16-bit NLEN (one's complement of LEN)
        let nlen_bytes = (!(chunk_len as u16)).to_le_bytes();
        out.extend_from_slice(&nlen_bytes);

        // Block payload data
        out.extend_from_slice(&data[offset..offset + chunk_len]);
        offset += chunk_len;
    }

    if data.is_empty() {
        out.push(0x01); // BFINAL = 1, BTYPE = 00
        out.extend_from_slice(&[0x00, 0x00, 0xff, 0xff]);
    }

    out
}

/// Decompress raw DEFLATE data slice `data` (RFC 1951): stored, fixed Huffman
/// and dynamic Huffman blocks.
///
/// Stops after the block with BFINAL set; bytes after it (a zlib trailer, say)
/// are ignored. An input that ends before such a block returns
/// [`Error::TruncatedInput`]; a reserved block type, a bad Huffman table, or a
/// distance that reaches before the output returns [`Error::CorruptData`].
/// The output is unbounded: use [`decompress_deflate_limited`] on untrusted
/// input.
pub fn decompress_deflate(data: &[u8]) -> Result<Vec<u8>, Error> {
    decompress_deflate_limited(data, usize::MAX)
}

/// As [`decompress_deflate`], but fails with [`Error::OutputLimit`] as soon as
/// the output would pass `max_out` bytes, so a small hostile stream cannot
/// grow without bound.
pub fn decompress_deflate_limited(data: &[u8], max_out: usize) -> Result<Vec<u8>, Error> {
    decompress_deflate_prefix(data, max_out).map(|(out, _)| out)
}

/// As [`decompress_deflate_limited`], and also returns how many input bytes
/// the DEFLATE stream took (up to the byte its final block ends in), so a
/// caller can find what follows it: a zlib trailer, or the next entry of a
/// packfile.
pub fn decompress_deflate_prefix(data: &[u8], max_out: usize) -> Result<(Vec<u8>, usize), Error> {
    let mut r = Bits {
        data,
        pos: 0,
        bit: 0,
    };
    let mut out = Vec::new();
    loop {
        let last = r.bits(1)? == 1;
        match r.bits(2)? {
            0 => stored(&mut r, &mut out, max_out)?,
            1 => {
                let (lit, dist) = fixed_codes()?;
                codes(&mut r, &mut out, max_out, &lit, &dist)?;
            }
            2 => {
                let (lit, dist) = read_tables(&mut r)?;
                codes(&mut r, &mut out, max_out, &lit, &dist)?;
            }
            _ => return Err(Error::CorruptData),
        }
        if last {
            r.align();
            return Ok((out, r.pos));
        }
    }
}

/// LSB-first bit reader over a byte slice.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u8,
}

impl Bits<'_> {
    /// The next `n` (at most 16) bits, least significant first.
    fn bits(&mut self, n: u8) -> Result<u32, Error> {
        let mut v = 0u32;
        for i in 0..n {
            let byte = *self.data.get(self.pos).ok_or(Error::TruncatedInput)?;
            v |= u32::from((byte >> self.bit) & 1) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(v)
    }

    /// Skips to the next byte boundary.
    fn align(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }
}

fn push(out: &mut Vec<u8>, max_out: usize, byte: u8) -> Result<(), Error> {
    if out.len() >= max_out {
        return Err(Error::OutputLimit);
    }
    out.push(byte);
    Ok(())
}

fn stored(r: &mut Bits, out: &mut Vec<u8>, max_out: usize) -> Result<(), Error> {
    r.align();
    let head = r.data.get(r.pos..r.pos + 4).ok_or(Error::TruncatedInput)?;
    let len = usize::from(u16::from_le_bytes([head[0], head[1]]));
    let nlen = u16::from_le_bytes([head[2], head[3]]);
    r.pos += 4;
    if (len as u16) != !nlen {
        return Err(Error::CorruptData);
    }
    let body = r
        .data
        .get(r.pos..r.pos + len)
        .ok_or(Error::TruncatedInput)?;
    if out.len().saturating_add(len) > max_out {
        return Err(Error::OutputLimit);
    }
    out.extend_from_slice(body);
    r.pos += len;
    Ok(())
}

/// A canonical Huffman code: how many codes have each length, and the symbols
/// in code order (the layout RFC 1951 §3.2.2 defines).
struct Huffman {
    count: [u16; 16],
    symbol: Vec<u16>,
}

impl Huffman {
    /// Builds the code for per-symbol bit `lengths` (0 = unused). An
    /// over-subscribed set is corrupt; an incomplete one is allowed (a
    /// distance code may have a single code), and decoding a missing code
    /// fails then.
    fn new(lengths: &[u8]) -> Result<Self, Error> {
        let mut count = [0u16; 16];
        for &l in lengths {
            count[usize::from(l)] += 1;
        }
        let mut left = 1i32;
        for &c in &count[1..] {
            left = (left << 1) - i32::from(c);
            if left < 0 {
                return Err(Error::CorruptData);
            }
        }
        let mut offs = [0u16; 16];
        for len in 1..15 {
            offs[len + 1] = offs[len] + count[len];
        }
        let mut symbol = vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbol[usize::from(offs[usize::from(l)])] = sym as u16;
                offs[usize::from(l)] += 1;
            }
        }
        Ok(Self { count, symbol })
    }

    fn decode(&self, r: &mut Bits) -> Result<u16, Error> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= r.bits(1)? as i32;
            let count = i32::from(self.count[len]);
            if code - count < first {
                return Ok(self.symbol[(index + (code - first)) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(Error::CorruptData)
    }
}

/// The fixed codes of RFC 1951 §3.2.6 (literal/length, distance).
fn fixed_codes() -> Result<(Huffman, Huffman), Error> {
    let mut lit = [8u8; 288];
    lit[144..256].fill(9);
    lit[256..280].fill(7);
    Ok((Huffman::new(&lit)?, Huffman::new(&[5u8; 30])?))
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
/// The order the code-length code's own lengths arrive in (RFC 1951 §3.2.7).
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// Reads a dynamic block's two codes from its header.
fn read_tables(r: &mut Bits) -> Result<(Huffman, Huffman), Error> {
    let nlen = r.bits(5)? as usize + 257;
    let ndist = r.bits(5)? as usize + 1;
    let ncode = r.bits(4)? as usize + 4;
    if nlen > 286 || ndist > 30 {
        return Err(Error::CorruptData);
    }
    let mut cl = [0u8; 19];
    for &slot in &CL_ORDER[..ncode] {
        cl[slot] = r.bits(3)? as u8;
    }
    let cl_code = Huffman::new(&cl)?;
    let mut lengths = [0u8; 286 + 30];
    let mut i = 0;
    while i < nlen + ndist {
        let sym = cl_code.decode(r)?;
        let (value, repeat) = match sym {
            0..=15 => (sym as u8, 1),
            16 => {
                let prev = *lengths[..i].last().ok_or(Error::CorruptData)?;
                (prev, 3 + r.bits(2)? as usize)
            }
            17 => (0, 3 + r.bits(3)? as usize),
            _ => (0, 11 + r.bits(7)? as usize),
        };
        if i + repeat > nlen + ndist {
            return Err(Error::CorruptData);
        }
        lengths[i..i + repeat].fill(value);
        i += repeat;
    }
    // The end-of-block code must exist, or the block could never end.
    if lengths[256] == 0 {
        return Err(Error::CorruptData);
    }
    Ok((
        Huffman::new(&lengths[..nlen])?,
        Huffman::new(&lengths[nlen..nlen + ndist])?,
    ))
}

/// Decodes one compressed block's symbols into `out`.
fn codes(
    r: &mut Bits,
    out: &mut Vec<u8>,
    max_out: usize,
    lit: &Huffman,
    dist: &Huffman,
) -> Result<(), Error> {
    loop {
        let sym = usize::from(lit.decode(r)?);
        match sym {
            0..=255 => push(out, max_out, sym as u8)?,
            256 => return Ok(()),
            257..=285 => {
                let i = sym - 257;
                let len = usize::from(LEN_BASE[i]) + r.bits(LEN_EXTRA[i])? as usize;
                let d = usize::from(dist.decode(r)?);
                if d >= 30 {
                    return Err(Error::CorruptData);
                }
                let back = usize::from(DIST_BASE[d]) + r.bits(DIST_EXTRA[d])? as usize;
                if back > out.len() {
                    return Err(Error::CorruptData);
                }
                if out.len().saturating_add(len) > max_out {
                    return Err(Error::OutputLimit);
                }
                // May overlap itself, so copy a byte at a time.
                for _ in 0..len {
                    out.push(out[out.len() - back]);
                }
            }
            _ => return Err(Error::CorruptData),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deflate_roundtrips() {
        let original = b"Hello Rusty Mill! Sovereign zero-dependency DEFLATE engine test.";
        let compressed = compress_deflate(original, CompressionLevel::Default);
        let decompressed = decompress_deflate(&compressed).unwrap();
        assert_eq!(decompressed, original);
    }

    #[test]
    fn deflate_roundtrips_empty_input() {
        let compressed = compress_deflate(b"", CompressionLevel::Default);
        let decompressed = decompress_deflate(&compressed).unwrap();
        assert_eq!(decompressed, b"");
    }

    #[test]
    fn decompress_rejects_empty_slice_as_truncated() {
        let result = decompress_deflate(&[]);
        assert_eq!(result, Err(Error::TruncatedInput));
    }

    #[test]
    fn decompress_rejects_non_final_stored_block_with_no_successor() {
        // A single non-final (BFINAL=0), empty stored block with no following
        // block: the stream ends without ever setting BFINAL, so this must be
        // treated as truncated input rather than a successful empty decode.
        let truncated = [0x00, 0x00, 0x00, 0xff, 0xff];
        let result = decompress_deflate(&truncated);
        assert_eq!(result, Err(Error::TruncatedInput));
    }

    #[test]
    fn a_reserved_block_type_is_corrupt() {
        // BFINAL=1, BTYPE=11.
        assert_eq!(decompress_deflate(&[0x07]), Err(Error::CorruptData));
    }

    #[test]
    fn a_fixed_block_that_stops_early_is_truncated() {
        // BFINAL=0, BTYPE=01, then nothing.
        assert_eq!(decompress_deflate(&[0x02]), Err(Error::TruncatedInput));
    }

    #[test]
    fn reads_a_fixed_huffman_block() {
        // `printf hello | gzip -n -1` payload (zlib's deflate, fixed codes).
        let raw = [0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00];
        assert_eq!(decompress_deflate(&raw).unwrap(), b"hello");
    }

    #[test]
    fn reads_a_dynamic_block_with_back_references() {
        let raw = include_bytes!("testdata/dynamic.deflate");
        let want = include_bytes!("testdata/dynamic.txt");
        assert_eq!(decompress_deflate(raw).unwrap(), want);
    }

    #[test]
    fn an_overlapping_copy_repeats_the_run() {
        // "a" then a length-5 copy at distance 1: zlib writes this for "aaaaaa".
        let raw = [0x4b, 0x4c, 0x04, 0x01, 0x00];
        assert_eq!(decompress_deflate(&raw).unwrap(), b"aaaaaa");
    }

    #[test]
    fn a_distance_before_the_start_is_corrupt() {
        // Fixed block: copy (len 3, dist 1) with nothing written yet.
        let raw = [0x03, 0x02, 0x00];
        assert_eq!(decompress_deflate(&raw), Err(Error::CorruptData));
    }

    #[test]
    fn the_output_limit_stops_a_run_early() {
        let raw = [0x4b, 0x4c, 0x04, 0x01, 0x00];
        assert_eq!(decompress_deflate_limited(&raw, 6).unwrap(), b"aaaaaa");
        assert_eq!(decompress_deflate_limited(&raw, 5), Err(Error::OutputLimit));
        let stored = compress_deflate(b"0123456789", CompressionLevel::Fast);
        assert_eq!(
            decompress_deflate_limited(&stored, 9),
            Err(Error::OutputLimit)
        );
    }

    #[test]
    fn the_prefix_form_reports_the_bytes_the_stream_took() {
        let mut raw = vec![0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00];
        let own = raw.len();
        raw.extend_from_slice(&[0xde, 0xad]);
        assert_eq!(
            decompress_deflate_prefix(&raw, usize::MAX).unwrap(),
            (b"hello".to_vec(), own)
        );
        let stored = compress_deflate(b"abc", CompressionLevel::Fast);
        let n = stored.len();
        let (out, used) = decompress_deflate_prefix(&stored, usize::MAX).unwrap();
        assert_eq!((out.as_slice(), used), (&b"abc"[..], n));
    }

    #[test]
    fn bytes_after_the_final_block_are_ignored() {
        let mut raw = vec![0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00];
        raw.extend_from_slice(&[0xde, 0xad]);
        assert_eq!(decompress_deflate(&raw).unwrap(), b"hello");
    }
}
