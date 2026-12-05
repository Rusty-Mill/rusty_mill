//! A first-party QR Code encoder for pairing links (C57): byte mode, error
//! correction level L, versions 1 to 10 (up to 271 bytes), no new dependency.
//!
//! [`encode`] returns the symbol as a [`Qr`]; [`Qr::half_blocks`] draws it as
//! text, two rows to a line, with the quiet zone the scanners need. The
//! tables are ISO/IEC 18004's, for level L only; tests check the modules
//! against a reference encoder's.

/// The largest version supported.
const MAX_VERSION: usize = 10;
/// Error-correction codewords per block, level L, versions 1 to 10.
const ECC_PER_BLOCK: [usize; MAX_VERSION] = [7, 10, 15, 20, 26, 18, 20, 24, 30, 18];
/// Blocks, level L, versions 1 to 10.
const BLOCKS: [usize; MAX_VERSION] = [1, 1, 1, 1, 1, 2, 2, 2, 2, 4];
/// Modules of quiet zone drawn around the symbol.
const QUIET: i32 = 4;

/// A QR symbol: a square of dark (`true`) and light modules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Qr {
    size: usize,
    dark: Vec<bool>,
}

/// Why a payload cannot be encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLong(pub usize);

impl std::fmt::Display for TooLong {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} bytes do not fit a QR code (most {})",
            self.0,
            capacity(MAX_VERSION)
        )
    }
}

impl std::error::Error for TooLong {}

/// Modules that carry data and error correction in `version`.
fn raw_modules(version: usize) -> usize {
    let mut n = (16 * version + 128) * version + 64;
    if version >= 2 {
        let a = version / 7 + 2;
        n -= (25 * a - 10) * a - 55;
        if version >= 7 {
            n -= 36;
        }
    }
    n
}

fn data_codewords(version: usize) -> usize {
    raw_modules(version) / 8 - ECC_PER_BLOCK[version - 1] * BLOCKS[version - 1]
}

/// Most payload bytes `version` holds in byte mode.
fn capacity(version: usize) -> usize {
    // 4 mode bits + 8 count bits (16 from version 10) + the bytes.
    let head = if version >= 10 { 20 } else { 12 };
    (data_codewords(version) * 8 - head) / 8
}

/// Encodes `payload`, choosing the smallest version and the lowest-penalty mask.
pub fn encode(payload: &[u8]) -> Result<Qr, TooLong> {
    let version = (1..=MAX_VERSION)
        .find(|&v| payload.len() <= capacity(v))
        .ok_or(TooLong(payload.len()))?;
    let words = interleave(version, &data(version, payload));
    let base = Grid::new(version).with_data(&words);
    let best = (0..8)
        .map(|m| base.masked(m))
        .min_by_key(Grid::penalty)
        .unwrap_or(base);
    Ok(Qr {
        size: best.size,
        dark: best.dark,
    })
}

/// The data codewords: mode, count, bytes, terminator, padding.
fn data(version: usize, payload: &[u8]) -> Vec<u8> {
    let mut bits = Bits::default();
    bits.push(0b0100, 4);
    bits.push(payload.len() as u32, if version >= 10 { 16 } else { 8 });
    for &b in payload {
        bits.push(u32::from(b), 8);
    }
    let total = data_codewords(version) * 8;
    bits.push(0, (total - bits.0.len()).min(4));
    bits.push(0, bits.0.len().wrapping_neg() % 8);
    let mut out = bits.bytes();
    for pad in [0xEC, 0x11].into_iter().cycle() {
        if out.len() >= data_codewords(version) {
            break;
        }
        out.push(pad);
    }
    out
}

#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn push(&mut self, value: u32, count: usize) {
        self.0.extend((0..count).rev().map(|i| value >> i & 1 == 1));
    }

    fn bytes(&self) -> Vec<u8> {
        self.0
            .chunks(8)
            .map(|c| c.iter().fold(0u8, |a, &b| a << 1 | u8::from(b)))
            .collect()
    }
}

/// Splits into blocks, appends each block's Reed-Solomon code, interleaves.
fn interleave(version: usize, data: &[u8]) -> Vec<u8> {
    let (blocks, ecc_len) = (BLOCKS[version - 1], ECC_PER_BLOCK[version - 1]);
    let short = raw_modules(version) / 8 / blocks - ecc_len;
    let first_long = blocks - raw_modules(version) / 8 % blocks;
    let divisor = divisor(ecc_len);
    let mut rows: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut at = 0;
    for i in 0..blocks {
        let len = short + usize::from(i >= first_long);
        let block = data[at..at + len].to_vec();
        at += len;
        rows.push((rem(&block, &divisor), block));
    }
    let mut out = Vec::new();
    for i in 0..=short {
        out.extend(rows.iter().filter_map(|(_, d)| d.get(i)));
    }
    for i in 0..ecc_len {
        out.extend(rows.iter().map(|(e, _)| e[i]));
    }
    out
}

/// GF(256) product, modulo x^8 + x^4 + x^3 + x^2 + 1.
fn mul(x: u8, y: u8) -> u8 {
    let mut z = 0u16;
    for i in (0..8).rev() {
        z = (z << 1) ^ ((z >> 7) * 0x11D);
        z ^= u16::from(y >> i & 1) * u16::from(x);
    }
    z as u8
}

/// The generator polynomial of degree `n`, without its leading 1.
fn divisor(n: usize) -> Vec<u8> {
    let mut poly = vec![0u8; n];
    poly[n - 1] = 1;
    let mut root = 1u8;
    for _ in 0..n {
        for j in 0..n {
            poly[j] = mul(poly[j], root) ^ poly.get(j + 1).copied().unwrap_or(0);
        }
        root = mul(root, 2);
    }
    poly
}

/// The remainder of `data` divided by `divisor`: the block's ECC.
fn rem(data: &[u8], divisor: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; divisor.len()];
    for &b in data {
        let factor = b ^ out.remove(0);
        out.push(0);
        for (o, &d) in out.iter_mut().zip(divisor) {
            *o ^= mul(d, factor);
        }
    }
    out
}

/// The modules while the symbol is built; `fixed` marks function patterns.
#[derive(Clone)]
struct Grid {
    version: usize,
    size: usize,
    dark: Vec<bool>,
    fixed: Vec<bool>,
}

impl Grid {
    fn new(version: usize) -> Self {
        let size = version * 4 + 17;
        let mut g = Self {
            version,
            size,
            dark: vec![false; size * size],
            fixed: vec![false; size * size],
        };
        g.function_patterns();
        g
    }

    fn set(&mut self, x: usize, y: usize, dark: bool) {
        self.dark[y * self.size + x] = dark;
        self.fixed[y * self.size + x] = true;
    }

    fn get(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.size + x]
    }

    fn function_patterns(&mut self) {
        let n = self.size;
        for i in 0..n {
            self.set(6, i, i % 2 == 0);
            self.set(i, 6, i % 2 == 0);
        }
        for (cx, cy) in [(3, 3), (n - 4, 3), (3, n - 4)] {
            for dy in -4i32..=4 {
                for dx in -4i32..=4 {
                    let (x, y) = (cx as i32 + dx, cy as i32 + dy);
                    if (0..n as i32).contains(&x) && (0..n as i32).contains(&y) {
                        let d = dx.abs().max(dy.abs());
                        self.set(x as usize, y as usize, d != 2 && d != 4);
                    }
                }
            }
        }
        let pos = self.alignment();
        for (i, &cy) in pos.iter().enumerate() {
            for (j, &cx) in pos.iter().enumerate() {
                if (i == 0 && j == 0)
                    || (i == 0 && j == pos.len() - 1)
                    || (i == pos.len() - 1 && j == 0)
                {
                    continue;
                }
                for dy in -2i32..=2 {
                    for dx in -2i32..=2 {
                        let d = dx.abs().max(dy.abs());
                        self.set((cx as i32 + dx) as usize, (cy as i32 + dy) as usize, d != 1);
                    }
                }
            }
        }
        self.format(0);
        self.set(8, n - 8, true);
        if self.version >= 7 {
            self.version_info();
        }
    }

    fn alignment(&self) -> Vec<usize> {
        if self.version == 1 {
            return Vec::new();
        }
        let count = self.version / 7 + 2;
        let step = (self.version * 4 + 4).div_ceil(count * 2 - 2) * 2;
        let mut pos = vec![6];
        pos.extend((0..count - 1).map(|i| self.size - 7 - i * step).rev());
        pos
    }

    fn version_info(&mut self) {
        let v = self.version as u32;
        let mut r = v;
        for _ in 0..12 {
            r = (r << 1) ^ ((r >> 11) * 0x1F25);
        }
        let bits = v << 12 | r;
        for i in 0..18 {
            let bit = bits >> i & 1 == 1;
            let (a, b) = (self.size - 11 + i % 3, i / 3);
            self.set(a, b, bit);
            self.set(b, a, bit);
        }
    }

    /// Writes the format bits (level L, `mask`) into both copies.
    fn format(&mut self, mask: u32) {
        let data = 0b01 << 3 | mask;
        let mut r = data;
        for _ in 0..10 {
            r = (r << 1) ^ ((r >> 9) * 0x537);
        }
        let bits = (data << 10 | r) ^ 0x5412;
        let bit = |i: u32| bits >> i & 1 == 1;
        let n = self.size;
        for i in 0..=5 {
            self.set(8, i as usize, bit(i));
        }
        self.set(8, 7, bit(6));
        self.set(8, 8, bit(7));
        self.set(7, 8, bit(8));
        for i in 9..15 {
            self.set(14 - i as usize, 8, bit(i));
        }
        for i in 0..8 {
            self.set(n - 1 - i as usize, 8, bit(i));
        }
        for i in 8..15 {
            self.set(8, n - 15 + i as usize, bit(i));
        }
    }

    /// Places `words` in the zigzag over the free modules.
    fn with_data(mut self, words: &[u8]) -> Self {
        let n = self.size as i32;
        let mut i = 0;
        let mut right = n - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for vert in 0..n {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let up = (right + 1) & 2 == 0;
                    let y = if up { n - 1 - vert } else { vert } as usize;
                    if !self.fixed[y * self.size + x] && i < words.len() * 8 {
                        self.dark[y * self.size + x] = words[i / 8] >> (7 - i % 8) & 1 == 1;
                        i += 1;
                    }
                }
            }
            right -= 2;
        }
        self
    }

    /// A copy with `mask` applied to the data modules and its format bits.
    fn masked(&self, mask: u32) -> Self {
        let mut g = self.clone();
        for y in 0..self.size {
            for x in 0..self.size {
                if !self.fixed[y * self.size + x] && flips(mask, x, y) {
                    g.dark[y * self.size + x] ^= true;
                }
            }
        }
        g.format(mask);
        g
    }

    fn penalty(&self) -> usize {
        let n = self.size;
        let mut score = 0;
        let lines: Vec<Vec<bool>> = (0..n)
            .map(|y| (0..n).map(|x| self.get(x, y)).collect())
            .chain((0..n).map(|x| (0..n).map(|y| self.get(x, y)).collect()))
            .collect();
        for line in &lines {
            score += runs(line) + finders(line);
        }
        for y in 0..n - 1 {
            for x in 0..n - 1 {
                let c = self.get(x, y);
                if c == self.get(x + 1, y) && c == self.get(x, y + 1) && c == self.get(x + 1, y + 1)
                {
                    score += 3;
                }
            }
        }
        let dark = self.dark.iter().filter(|&&d| d).count();
        let k = (dark * 20)
            .abs_diff(n * n * 10)
            .div_ceil(n * n)
            .saturating_sub(1);
        score + k * 10
    }
}

fn flips(mask: u32, x: usize, y: usize) -> bool {
    let (x, y) = (x as u32, y as u32);
    match mask {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => (x / 3 + y / 2) % 2 == 0,
        5 => x * y % 2 + x * y % 3 == 0,
        6 => (x * y % 2 + x * y % 3) % 2 == 0,
        _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
    }
}

/// Penalty for runs of five or more like modules in a line.
fn runs(line: &[bool]) -> usize {
    let mut score = 0;
    let mut len = 0;
    for (i, &m) in line.iter().enumerate() {
        len = if i > 0 && m == line[i - 1] {
            len + 1
        } else {
            1
        };
        score += match len {
            5 => 3,
            6.. => 1,
            _ => 0,
        };
    }
    score
}

/// Penalty for finder-like 1:1:3:1:1 patterns with four light modules beside.
fn finders(line: &[bool]) -> usize {
    const P: [bool; 11] = [
        true, false, true, true, true, false, true, false, false, false, false,
    ];
    let n = line.len();
    let mut score = 0;
    for i in 0..n.saturating_sub(10) {
        let w = &line[i..i + 11];
        let fwd = w == P;
        let back = w.iter().rev().eq(P.iter());
        score += 40 * (usize::from(fwd) + usize::from(back));
    }
    score
}

impl Qr {
    /// Modules per side.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Whether the module at (`x`, `y`) is dark; outside the symbol is light.
    pub fn dark(&self, x: i32, y: i32) -> bool {
        let n = self.size as i32;
        (0..n).contains(&x) && (0..n).contains(&y) && self.dark[(y * n + x) as usize]
    }

    /// The symbol as text: one half block per module, two rows to a line,
    /// dark modules drawn as ink on a light background, so that it scans on
    /// a dark terminal. A quiet zone of four modules surrounds it.
    pub fn half_blocks(&self) -> String {
        let n = self.size as i32;
        let mut out = String::new();
        for y in (-QUIET..n + QUIET).step_by(2) {
            for x in -QUIET..n + QUIET {
                out.push(match (self.dark(x, y), self.dark(x, y + 1)) {
                    (false, false) => '\u{2588}',
                    (true, false) => '\u{2584}',
                    (false, true) => '\u{2580}',
                    (true, true) => ' ',
                });
            }
            out.push('\n');
        }
        out
    }
}

#[cfg(test)]
mod tests;
