//! Codec-free image fixtures (D242): bytes assembled directly, padded to
//! exactly [`ImageSpec::size`], so the plan knows every size in advance.
//!
//! - **PNG:** RGB, stored (uncompressed) deflate, so identical pixels give
//!   identical IDAT bytes. Metadata is one `tEXt` chunk; richness 0 carries an
//!   empty private `leLp` chunk instead, so the chunk count is fixed.
//! - **JPEG:** grayscale baseline, DC only (every 8x8 block flat), quantizer 1,
//!   the standard luminance DC table and a one-code AC table holding EOB.
//!   Metadata is an APP1 segment; padding is COM segments before SOS.

use crate::bytes::opaque_fill;
use crate::plan::{ImageFormat, ImageSpec, META_STEP};

/// Encodes `spec`; the result is exactly `spec.size()` bytes.
#[must_use]
pub fn encode(spec: &ImageSpec) -> Vec<u8> {
    match spec.format {
        ImageFormat::Png => png(spec),
        ImageFormat::Jpeg => jpeg(spec),
    }
}

/// Printable metadata text of `len` bytes from metadata id `meta`.
fn meta_text(meta: u64, len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len];
    opaque_fill(meta, 0, &mut v);
    v.iter_mut().for_each(|b| *b = b'a' + *b % 26);
    v
}

fn meta_len(spec: &ImageSpec) -> usize {
    // At most 3 * 64 bytes.
    #[allow(clippy::cast_possible_truncation)]
    let n = (META_STEP * u64::from(spec.richness)) as usize;
    n
}

// ---------------------------------------------------------------- PNG

fn png(spec: &ImageSpec) -> Vec<u8> {
    let (w, h) = (spec.width as usize, spec.height as usize);
    let mut out = Vec::with_capacity(usize::try_from(spec.size()).unwrap_or(0));
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&spec.width.to_be_bytes());
    ihdr.extend_from_slice(&spec.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    let n = meta_len(spec);
    if n == 0 {
        chunk(&mut out, b"leLp", &[]);
    } else {
        let mut text = b"Comment\0".to_vec();
        text.extend(meta_text(spec.meta, n - text.len()));
        chunk(&mut out, b"tEXt", &text);
    }
    let row = 1 + 3 * w;
    let mut raw = vec![0u8; row * h];
    let mut pixels = vec![0u8; 3 * w * h];
    opaque_fill(spec.pixels, 0, &mut pixels);
    for (y, line) in raw.chunks_exact_mut(row).enumerate() {
        line[1..].copy_from_slice(&pixels[y * 3 * w..(y + 1) * 3 * w]);
    }
    chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    // Chunk data here is at most a few MiB.
    #[allow(clippy::cast_possible_truncation)]
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, b) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        // Each block is at most 65 535 bytes.
        #[allow(clippy::cast_possible_truncation)]
        let len = b.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(b);
    }
    z.extend_from_slice(&adler32(raw).to_be_bytes());
    z
}

/// CRC-32 (IEEE), as PNG uses.
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= 65_521;
        b %= 65_521;
    }
    (b << 16) | a
}

// ---------------------------------------------------------------- JPEG

/// Standard luminance DC table (ITU T.81 K.3): code counts by length, symbols 0..=11.
const DC_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];

/// Canonical Huffman codes `(code, length)` for symbols in order.
fn canonical(bits: &[u8; 16]) -> Vec<(u16, u8)> {
    let mut codes = Vec::new();
    let mut code = 0u16;
    for (i, &n) in bits.iter().enumerate() {
        // Lengths are 1..=16.
        #[allow(clippy::cast_possible_truncation)]
        let len = i as u8 + 1;
        for _ in 0..n {
            codes.push((code, len));
            code += 1;
        }
        code <<= 1;
    }
    codes
}

struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    n: u8,
}

impl BitWriter {
    fn put(&mut self, bits: u16, len: u8) {
        for i in (0..len).rev() {
            self.acc = (self.acc << 1) | u32::from((bits >> i) & 1);
            self.n += 1;
            if self.n == 8 {
                // The low 8 bits hold the byte.
                #[allow(clippy::cast_possible_truncation)]
                let byte = self.acc as u8;
                self.out.push(byte);
                if byte == 0xFF {
                    self.out.push(0x00);
                }
                self.acc = 0;
                self.n = 0;
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        while self.n != 0 {
            self.put(1, 1);
        }
        self.out
    }
}

/// Magnitude category and extra bits of a DC difference (T.81 F.1.2.1).
fn dc_bits(diff: i32) -> (u8, u16) {
    let mag = diff.unsigned_abs();
    // Categories are at most 11 for differences within +-2040.
    #[allow(clippy::cast_possible_truncation)]
    let cat = (32 - mag.leading_zeros()) as u8;
    let extra = if diff < 0 { diff - 1 } else { diff };
    // Only the low `cat` bits are emitted.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let extra = (extra as u32 & ((1u32 << cat) - 1)) as u16;
    (cat, extra)
}

fn segment(out: &mut Vec<u8>, marker: u8, data: &[u8]) {
    out.extend_from_slice(&[0xFF, marker]);
    // Segment payloads here are at most 65 533 bytes.
    #[allow(clippy::cast_possible_truncation)]
    out.extend_from_slice(&((data.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(data);
}

/// Flat 8x8 block levels (0..=255) in raster order.
pub fn jpeg_levels(spec: &ImageSpec) -> Vec<u8> {
    let blocks = (spec.width as usize / 8) * (spec.height as usize / 8);
    let mut levels = vec![0u8; blocks];
    opaque_fill(spec.pixels, 0, &mut levels);
    levels
}

fn jpeg(spec: &ImageSpec) -> Vec<u8> {
    let mut head = vec![0xFF, 0xD8];
    let n = meta_len(spec);
    if n > 0 {
        let mut app = b"LELMETA\0".to_vec();
        app.extend(meta_text(spec.meta, n - 4 - app.len()));
        segment(&mut head, 0xE1, &app);
    }
    let mut dqt = vec![0x00];
    dqt.extend_from_slice(&[1u8; 64]);
    segment(&mut head, 0xDB, &dqt);
    let mut sof = vec![8];
    // Image dimensions are at most 1536.
    #[allow(clippy::cast_possible_truncation)]
    let (h, w) = (spec.height as u16, spec.width as u16);
    sof.extend_from_slice(&h.to_be_bytes());
    sof.extend_from_slice(&w.to_be_bytes());
    sof.extend_from_slice(&[1, 1, 0x11, 0]);
    segment(&mut head, 0xC0, &sof);
    let mut dht = vec![0x00];
    dht.extend_from_slice(&DC_BITS);
    dht.extend(0u8..=11);
    segment(&mut head, 0xC4, &dht);
    let mut ac = vec![0x10, 1];
    ac.extend_from_slice(&[0u8; 15]);
    ac.push(0x00);
    segment(&mut head, 0xC4, &ac);

    let codes = canonical(&DC_BITS);
    let mut bits = BitWriter {
        out: Vec::new(),
        acc: 0,
        n: 0,
    };
    let mut prev = 0i32;
    for level in jpeg_levels(spec) {
        let dc = (i32::from(level) - 128) * 8;
        let (cat, extra) = dc_bits(dc - prev);
        let (code, len) = codes[usize::from(cat)];
        bits.put(code, len);
        bits.put(extra, cat);
        bits.put(0, 1); // EOB
        prev = dc;
    }
    let scan = bits.finish();

    let mut sos = Vec::new();
    segment(&mut sos, 0xDA, &[1, 1, 0x00, 0, 63, 0]);
    let fixed = head.len() + sos.len() + scan.len() + 2;
    let target = usize::try_from(spec.size()).unwrap_or(usize::MAX);
    let mut out = head;
    pad_com(&mut out, target.saturating_sub(fixed));
    out.extend(sos);
    out.extend(scan);
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

/// Appends COM segments totalling exactly `pad` bytes (`pad` is 0 or at least 4).
fn pad_com(out: &mut Vec<u8>, mut pad: usize) {
    const MAX_SEG: usize = 4 + 65_533;
    while pad > 0 {
        let mut seg = pad.min(MAX_SEG);
        // Never leave a remainder too small for its own segment.
        if pad - seg > 0 && pad - seg < 4 {
            seg -= 4;
        }
        segment(out, 0xFE, &vec![b' '; seg - 4]);
        pad -= seg;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(format: ImageFormat, w: u32, h: u32, richness: u8) -> ImageSpec {
        ImageSpec {
            format,
            width: w,
            height: h,
            pixels: 77,
            meta: 5 + u64::from(richness),
            richness,
        }
    }

    #[test]
    fn crc32_matches_the_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn sizes_are_exact_for_every_format_and_richness() {
        for format in [ImageFormat::Png, ImageFormat::Jpeg] {
            for r in 0..=3 {
                for (w, h) in [(64, 64), (128, 72), (1536, 1536), (64, 1536)] {
                    let s = spec(format, w, h, r);
                    assert_eq!(encode(&s).len() as u64, s.size(), "{format:?} {w}x{h} r{r}");
                }
            }
        }
    }

    /// Parses PNG chunks, checks every CRC and returns (chunk types, raw scanlines).
    fn png_parts(b: &[u8]) -> (Vec<String>, Vec<u8>) {
        assert_eq!(&b[..8], b"\x89PNG\r\n\x1a\n");
        let (mut i, mut kinds, mut idat) = (8, Vec::new(), Vec::new());
        while i < b.len() {
            let len = u32::from_be_bytes(b[i..i + 4].try_into().expect("4")) as usize;
            let body = &b[i + 4..i + 8 + len];
            let crc = u32::from_be_bytes(b[i + 8 + len..i + 12 + len].try_into().expect("4"));
            assert_eq!(crc, crc32(body), "chunk CRC");
            kinds.push(String::from_utf8_lossy(&body[..4]).into_owned());
            if &body[..4] == b"IDAT" {
                idat.extend_from_slice(&body[4..]);
            }
            i += 12 + len;
        }
        // Inflate stored blocks.
        let (mut j, mut raw) = (2, Vec::new());
        loop {
            let last = idat[j] & 1 == 1;
            let len = u16::from_le_bytes([idat[j + 1], idat[j + 2]]) as usize;
            raw.extend_from_slice(&idat[j + 5..j + 5 + len]);
            j += 5 + len;
            if last {
                break;
            }
        }
        assert_eq!(
            u32::from_be_bytes(idat[j..j + 4].try_into().expect("4")),
            adler32(&raw)
        );
        (kinds, raw)
    }

    #[test]
    fn png_decodes_and_same_pixels_share_idat() {
        let a = encode(&spec(ImageFormat::Png, 200, 72, 0));
        let b = encode(&spec(ImageFormat::Png, 200, 72, 3));
        let (ka, ra) = png_parts(&a);
        let (kb, rb) = png_parts(&b);
        assert_eq!(ka, ["IHDR", "leLp", "IDAT", "IEND"]);
        assert_eq!(kb, ["IHDR", "tEXt", "IDAT", "IEND"]);
        assert_eq!(ra, rb, "identical pixels");
        assert_eq!(ra.len(), 72 * (1 + 3 * 200));
        assert_ne!(a, b, "metadata differs");
    }

    /// Decodes our DC-only grayscale JPEG back to block levels.
    fn jpeg_levels_of(b: &[u8]) -> (u16, u16, Vec<u8>) {
        assert_eq!(&b[..2], [0xFF, 0xD8]);
        assert_eq!(&b[b.len() - 2..], [0xFF, 0xD9]);
        let (mut i, mut w, mut h, mut bits) = (2, 0, 0, [0u8; 16]);
        loop {
            assert_eq!(b[i], 0xFF);
            let marker = b[i + 1];
            let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
            let data = &b[i + 4..i + 2 + len];
            match marker {
                0xC0 => {
                    h = u16::from_be_bytes([data[1], data[2]]);
                    w = u16::from_be_bytes([data[3], data[4]]);
                }
                0xC4 if data[0] == 0x00 => bits.copy_from_slice(&data[1..17]),
                0xDA => {
                    i += 2 + len;
                    break;
                }
                _ => {}
            }
            i += 2 + len;
        }
        let mut scan = Vec::new();
        let mut k = i;
        while k < b.len() - 2 {
            scan.push(b[k]);
            k += if b[k] == 0xFF { 2 } else { 1 };
        }
        let codes = canonical(&bits);
        let mut pos = 0usize;
        let bit = |pos: &mut usize| -> u16 {
            let v = (scan[*pos / 8] >> (7 - *pos % 8)) & 1;
            *pos += 1;
            u16::from(v)
        };
        let blocks = (w as usize / 8) * (h as usize / 8);
        let (mut prev, mut levels) = (0i32, Vec::new());
        for _ in 0..blocks {
            let (mut code, mut len) = (0u16, 0u8);
            let cat = loop {
                code = (code << 1) | bit(&mut pos);
                len += 1;
                if let Some(c) = codes.iter().position(|&(cc, cl)| cc == code && cl == len) {
                    break c as u8;
                }
                assert!(len < 16, "bad DC code");
            };
            let mut extra = 0i32;
            for _ in 0..cat {
                extra = (extra << 1) | i32::from(bit(&mut pos));
            }
            let diff = if cat > 0 && extra < (1 << (cat - 1)) {
                extra - (1 << cat) + 1
            } else {
                extra
            };
            assert_eq!(bit(&mut pos), 0, "EOB");
            prev += diff;
            levels.push((prev / 8 + 128) as u8);
        }
        (w, h, levels)
    }

    #[test]
    fn jpeg_decodes_to_the_planned_levels_and_same_pixels_share_them() {
        let s0 = spec(ImageFormat::Jpeg, 128, 64, 0);
        let s2 = spec(ImageFormat::Jpeg, 128, 64, 2);
        let (w, h, l0) = jpeg_levels_of(&encode(&s0));
        let (_, _, l2) = jpeg_levels_of(&encode(&s2));
        assert_eq!((w, h), (128, 64));
        assert_eq!(l0, jpeg_levels(&s0));
        assert_eq!(l0, l2, "identical pixels");
        assert_ne!(encode(&s0), encode(&s2));
    }

    #[test]
    fn dc_category_bits_follow_t81() {
        assert_eq!(dc_bits(0), (0, 0));
        assert_eq!(dc_bits(1), (1, 1));
        assert_eq!(dc_bits(-1), (1, 0));
        assert_eq!(dc_bits(-3), (2, 0));
        assert_eq!(dc_bits(2040), (11, 2040));
    }
}
