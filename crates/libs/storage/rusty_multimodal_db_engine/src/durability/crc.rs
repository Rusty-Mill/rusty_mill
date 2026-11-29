//! CRC-32 (IEEE 802.3, reflected), as zlib computes it: the checksum the
//! batch journal (`crate::journal`) and the segment log
//! (`crate::generic::segment_log`) frame their entries with.
//!
//! Slicing-by-8 (paged-records design §5): eight bytes per table round
//! instead of one, which matters once every record read checks a CRC.
//! The tables are built at compile time, so there is no lazy init.

/// The reflected IEEE polynomial.
const POLY: u32 = 0xEDB8_8320;

/// `TABLES[0]` is the classic byte-at-a-time table; `TABLES[k][n]` is the
/// CRC of byte `n` followed by `k` zero bytes, which lets one round fold
/// eight input bytes.
const TABLES: [[u32; 256]; 8] = build_tables();

const fn build_tables() -> [[u32; 256]; 8] {
    let mut tables = [[0u32; 256]; 8];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { POLY ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        tables[0][n] = c;
        n += 1;
    }
    let mut t = 1;
    while t < 8 {
        let mut n = 0;
        while n < 256 {
            let prev = tables[t - 1][n];
            tables[t][n] = (prev >> 8) ^ tables[0][(prev & 0xFF) as usize];
            n += 1;
        }
        t += 1;
    }
    tables
}

/// An incremental CRC-32: feed it pieces with [`Self::update`], read the
/// checksum of everything fed with [`Self::finish`]. Splitting the input
/// differently gives the same result.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Crc32 {
    state: u32,
}

impl Default for Crc32 {
    fn default() -> Self {
        Self::new()
    }
}

impl Crc32 {
    /// A checksum of no bytes so far.
    pub(crate) const fn new() -> Self {
        Self { state: !0 }
    }

    /// Fold `bytes` into the checksum.
    pub(crate) fn update(&mut self, bytes: &[u8]) -> &mut Self {
        let mut c = self.state;
        let (chunks, remainder) = bytes.as_chunks::<8>();
        for chunk in chunks {
            // Each chunk is a `[u8; 8]`, so these indexes cannot panic.
            let lo = c ^ u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let hi = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            c = TABLES[7][(lo & 0xFF) as usize]
                ^ TABLES[6][((lo >> 8) & 0xFF) as usize]
                ^ TABLES[5][((lo >> 16) & 0xFF) as usize]
                ^ TABLES[4][(lo >> 24) as usize]
                ^ TABLES[3][(hi & 0xFF) as usize]
                ^ TABLES[2][((hi >> 8) & 0xFF) as usize]
                ^ TABLES[1][((hi >> 16) & 0xFF) as usize]
                ^ TABLES[0][(hi >> 24) as usize];
        }
        for &b in remainder {
            c = TABLES[0][((c ^ u32::from(b)) & 0xFF) as usize] ^ (c >> 8);
        }
        self.state = c;
        self
    }

    /// The checksum of every byte fed so far.
    pub(crate) const fn finish(&self) -> u32 {
        !self.state
    }
}

/// The CRC-32 of `bytes` in one call.
pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    Crc32::new().update(bytes).finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The byte-at-a-time reference the journal used before slicing-by-8.
    fn reference(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0u32, |c, b| {
            TABLES[0][((c ^ u32::from(*b)) & 0xFF) as usize] ^ (c >> 8)
        })
    }

    #[test]
    fn matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn slicing_by_8_matches_the_bytewise_reference_at_every_length() {
        let data: Vec<u8> = (0u32..1000)
            .map(|i| (i.wrapping_mul(131) % 251) as u8)
            .collect();
        for len in 0..data.len() {
            assert_eq!(crc32(&data[..len]), reference(&data[..len]), "length {len}");
        }
    }

    #[test]
    fn incremental_updates_match_one_shot_for_any_split() {
        let data: Vec<u8> = (0u8..=200).collect();
        let whole = crc32(&data);
        for split in 0..data.len() {
            let mut crc = Crc32::new();
            crc.update(&data[..split]).update(&data[split..]);
            assert_eq!(crc.finish(), whole, "split at {split}");
        }
    }
}
