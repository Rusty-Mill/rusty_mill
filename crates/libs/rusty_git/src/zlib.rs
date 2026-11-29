//! zlib (RFC 1950) framing around `rusty_compress`'s DEFLATE, for git's
//! loose-object storage format.
//!
//! [`compress`] produces a real, valid zlib stream (stored DEFLATE blocks)
//! that real `git`/`zlib` can decompress, verified in this crate's interop
//! tests by shelling out to the system `git cat-file`. [`decompress`] reads
//! any DEFLATE block type, so it also reads a loose object real git wrote.

use rusty_compress::{
    compress_deflate, decompress_deflate_limited, decompress_deflate_prefix, CompressionLevel,
    Error as DeflateError,
};

/// The most bytes [`decompress`] will inflate: 256 MiB, half of git's own
/// default `core.bigFileThreshold` (512 MiB). A stream that would inflate to
/// more is refused with [`ZlibError::TooLarge`] before it is held in memory,
/// so a small hostile object cannot grow without bound. Use
/// [`decompress_limited`] for a different budget.
pub const MAX_INFLATED_BYTES: usize = 256 * 1024 * 1024;

/// Errors from unwrapping a zlib stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZlibError {
    /// Stream is shorter than the minimum 2-byte header + 4-byte trailer.
    Truncated,
    /// The 2-byte `CMF`/`FLG` header failed the mod-31 check or isn't
    /// DEFLATE (`CM != 8`).
    BadHeader,
    /// The DEFLATE payload itself is corrupt or truncated.
    BadDeflate,
    /// The trailing Adler-32 checksum didn't match the decompressed data.
    ChecksumMismatch,
    /// The stream would inflate past the caller's byte budget.
    TooLarge,
}

impl core::fmt::Display for ZlibError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ZlibError::Truncated => write!(f, "zlib stream truncated"),
            ZlibError::BadHeader => write!(f, "zlib header invalid or not DEFLATE"),
            ZlibError::BadDeflate => write!(f, "DEFLATE payload corrupt or truncated"),
            ZlibError::ChecksumMismatch => write!(f, "zlib Adler-32 checksum mismatch"),
            ZlibError::TooLarge => write!(f, "zlib stream inflates past the byte budget"),
        }
    }
}

impl std::error::Error for ZlibError {}

/// Adler-32 checksum (RFC 1950 §9).
fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}

/// Compresses `data` into a real, spec-valid zlib stream (2-byte header +
/// DEFLATE stored-block payload + 4-byte big-endian Adler-32 trailer).
pub fn compress(data: &[u8]) -> Vec<u8> {
    let deflate = compress_deflate(data, CompressionLevel::Fast);
    let mut out = Vec::with_capacity(2 + deflate.len() + 4);
    // CMF = 0x78 (CM=8 DEFLATE, CINFO=7 -> 32K window); FLG = 0x01, chosen
    // so (CMF*256 + FLG) % 31 == 0 as RFC 1950 requires (FLEVEL=0/fastest,
    // FDICT=0 -- matches the well-known "fastest" zlib header).
    out.push(0x78);
    out.push(0x01);
    out.extend_from_slice(&deflate);
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// Decompresses a zlib stream, one [`compress`] wrote or real zlib's, within
/// [`MAX_INFLATED_BYTES`].
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, ZlibError> {
    decompress_limited(data, MAX_INFLATED_BYTES)
}

/// As [`decompress`], but refuses with [`ZlibError::TooLarge`] as soon as the
/// output would pass `max_out` bytes.
pub fn decompress_limited(data: &[u8], max_out: usize) -> Result<Vec<u8>, ZlibError> {
    if data.len() < 6 {
        return Err(ZlibError::Truncated);
    }
    check_header(data[0], data[1])?;
    let deflate = &data[2..data.len() - 4];
    let trailer = &data[data.len() - 4..];
    let expected_adler = u32::from_be_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let out = decompress_deflate_limited(deflate, max_out).map_err(map_deflate)?;
    if adler32(&out) != expected_adler {
        return Err(ZlibError::ChecksumMismatch);
    }
    Ok(out)
}

/// Decompresses the zlib stream at the start of `data`, ignoring what
/// follows it (the next entry of a packfile, say), and returns the output
/// with the number of input bytes the stream took, trailer included. The
/// output is held to `max_out` bytes and its Adler-32 is checked.
pub fn decompress_prefix(data: &[u8], max_out: usize) -> Result<(Vec<u8>, usize), ZlibError> {
    if data.len() < 6 {
        return Err(ZlibError::Truncated);
    }
    check_header(data[0], data[1])?;
    let (out, used) = decompress_deflate_prefix(&data[2..], max_out).map_err(map_deflate)?;
    let end = 2 + used + 4;
    let trailer = data.get(2 + used..end).ok_or(ZlibError::Truncated)?;
    let expected = u32::from_be_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    if adler32(&out) != expected {
        return Err(ZlibError::ChecksumMismatch);
    }
    Ok((out, end))
}

fn check_header(cmf: u8, flg: u8) -> Result<(), ZlibError> {
    // CM must be 8 (DEFLATE), and CMF*256+FLG a multiple of 31 (RFC 1950).
    if (cmf & 0x0F) != 8 || (u16::from(cmf) * 256 + u16::from(flg)) % 31 != 0 {
        return Err(ZlibError::BadHeader);
    }
    // A preset dictionary (FDICT) is not something git writes.
    if flg & 0x20 != 0 {
        return Err(ZlibError::BadHeader);
    }
    Ok(())
}

fn map_deflate(e: DeflateError) -> ZlibError {
    match e {
        DeflateError::OutputLimit => ZlibError::TooLarge,
        _ => ZlibError::BadDeflate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compress_then_decompress_round_trips() {
        let original = b"tree deadbeef\nparent cafef00d\nauthor A <a@b.c> 0 +0000\n\nmsg\n";
        let z = compress(original);
        assert_eq!(&z[..2], &[0x78, 0x01]);
        let back = decompress(&z).unwrap();
        assert_eq!(back, original);
    }

    #[test]
    fn empty_input_round_trips() {
        let z = compress(b"");
        let back = decompress(&z).unwrap();
        assert_eq!(back, b"");
    }

    #[test]
    fn corrupted_checksum_is_rejected() {
        let mut z = compress(b"hello");
        let last = z.len() - 1;
        z[last] ^= 0xFF;
        assert_eq!(decompress(&z), Err(ZlibError::ChecksumMismatch));
    }

    #[test]
    fn bad_header_is_rejected() {
        let mut z = compress(b"hello");
        z[0] = 0x00;
        assert_eq!(decompress(&z), Err(ZlibError::BadHeader));
    }

    #[test]
    fn the_budget_refuses_an_oversized_stream_with_a_clear_error() {
        let z = compress(&[7u8; 100]);
        assert_eq!(decompress_limited(&z, 100).unwrap(), vec![7u8; 100]);
        assert_eq!(decompress_limited(&z, 99), Err(ZlibError::TooLarge));
        // Real zlib's Huffman stream for "aaaaaa" copies 5 bytes by reference.
        let huff = [
            0x78, 0x9c, 0x4b, 0x4c, 0x04, 0x01, 0x00, 0x07, 0xfb, 0x02, 0x47,
        ];
        assert_eq!(decompress_limited(&huff, 6).unwrap(), b"aaaaaa");
        assert_eq!(decompress_limited(&huff, 5), Err(ZlibError::TooLarge));
    }

    #[test]
    fn the_prefix_form_stops_at_the_trailer_and_checks_it() {
        let huff = [
            0x78, 0x9c, 0x4b, 0x4c, 0x04, 0x01, 0x00, 0x07, 0xfb, 0x02, 0x47,
        ];
        let mut data = huff.to_vec();
        data.extend_from_slice(b"next entry");
        assert_eq!(
            decompress_prefix(&data, 6),
            Ok((b"aaaaaa".to_vec(), huff.len()))
        );
        assert_eq!(decompress_prefix(&data, 5), Err(ZlibError::TooLarge));
        data[huff.len() - 1] ^= 1;
        assert_eq!(
            decompress_prefix(&data, 6),
            Err(ZlibError::ChecksumMismatch)
        );
        assert_eq!(decompress_prefix(&huff[..8], 6), Err(ZlibError::Truncated));
    }
}
