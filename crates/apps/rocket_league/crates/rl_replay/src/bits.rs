//! The network stream's bit reader: LSB-first, not byte aligned.
//!
//! Every read names what it was reading, so a truncated stream reports where
//! it stopped. Reads never panic: asking for more bits than remain is a
//! [`Fault::Truncated`].

use crate::error::Fault;

/// Reads a byte slice one bit at a time, least significant bit first.
pub(crate) struct BitReader<'a> {
    data: &'a [u8],
    /// Next bit to read, counted from the start of `data`.
    pos: usize,
}

impl<'a> BitReader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0 }
    }

    /// Bits consumed so far.
    pub(crate) fn position(&self) -> usize {
        self.pos
    }

    /// Bits left.
    pub(crate) fn remaining(&self) -> usize {
        self.data.len() * 8 - self.pos
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    /// The next `n` (at most 64) bits as an integer, first bit lowest.
    pub(crate) fn read_bits(&mut self, n: u32, what: &'static str) -> Result<u64, Fault> {
        debug_assert!(n <= 64);
        if n as usize > self.remaining() {
            return Err(Fault::Truncated { what });
        }
        let start = self.pos / 8;
        let shift = self.pos % 8;
        // 64 bits at a shift of up to 7 span at most 9 bytes.
        let mut word = 0u128;
        for (i, &b) in self.data[start..].iter().take(9).enumerate() {
            word |= u128::from(b) << (8 * i);
        }
        self.pos += n as usize;
        let mask = if n == 64 { u64::MAX } else { (1u64 << n) - 1 };
        Ok(((word >> shift) as u64) & mask)
    }

    pub(crate) fn read_bit(&mut self, what: &'static str) -> Result<bool, Fault> {
        self.read_bits(1, what).map(|b| b == 1)
    }

    pub(crate) fn read_u8(&mut self, what: &'static str) -> Result<u8, Fault> {
        self.read_bits(8, what).map(|v| v as u8)
    }

    pub(crate) fn read_i8(&mut self, what: &'static str) -> Result<i8, Fault> {
        self.read_bits(8, what).map(|v| v as i8)
    }

    pub(crate) fn read_u32(&mut self, what: &'static str) -> Result<u32, Fault> {
        self.read_bits(32, what).map(|v| v as u32)
    }

    pub(crate) fn read_i32(&mut self, what: &'static str) -> Result<i32, Fault> {
        self.read_bits(32, what).map(|v| v as i32)
    }

    pub(crate) fn read_u64(&mut self, what: &'static str) -> Result<u64, Fault> {
        self.read_bits(64, what)
    }

    pub(crate) fn read_i64(&mut self, what: &'static str) -> Result<i64, Fault> {
        self.read_bits(64, what).map(|v| v as i64)
    }

    pub(crate) fn read_f32(&mut self, what: &'static str) -> Result<f32, Fault> {
        self.read_u32(what).map(f32::from_bits)
    }

    /// `n` whole bytes read from the (unaligned) stream.
    pub(crate) fn read_bytes(&mut self, n: usize, what: &'static str) -> Result<Vec<u8>, Fault> {
        if n.saturating_mul(8) > self.remaining() {
            return Err(Fault::Truncated { what });
        }
        (0..n).map(|_| self.read_u8(what)).collect()
    }

    /// An integer in `[0, max)` written with just enough bits: the top bit is
    /// only present when the value could reach it. This is the format's
    /// "compressed int", used for actor ids, stream ids and vector sizes.
    pub(crate) fn read_max(&mut self, max: u64, what: &'static str) -> Result<u64, Fault> {
        let bits = (u64::BITS - max.leading_zeros()).max(1) - 1;
        let low = self.read_bits(bits, what)?;
        let high = low + (1u64 << bits);
        if high >= max {
            return Ok(low);
        }
        Ok(if self.read_bit(what)? { high } else { low })
    }

    /// A flag bit, then `f` when it is set.
    pub(crate) fn optional<T>(
        &mut self,
        what: &'static str,
        f: impl FnOnce(&mut Self) -> Result<T, Fault>,
    ) -> Result<Option<T>, Fault> {
        if self.read_bit(what)? {
            f(self).map(Some)
        } else {
            Ok(None)
        }
    }
}

/// Test helper: writes values LSB-first, the inverse of [`BitReader`].
#[cfg(test)]
#[derive(Default)]
pub(crate) struct BitWriter {
    bytes: Vec<u8>,
    bits: usize,
}

#[cfg(test)]
impl BitWriter {
    pub(crate) fn put(&mut self, value: u64, n: u32) -> &mut Self {
        for i in 0..n {
            if self.bits % 8 == 0 {
                self.bytes.push(0);
            }
            let bit = ((value >> i) & 1) as u8;
            *self.bytes.last_mut().unwrap_or(&mut 0) |= bit << (self.bits % 8);
            self.bits += 1;
        }
        self
    }

    pub(crate) fn bit(&mut self, v: bool) -> &mut Self {
        self.put(u64::from(v), 1)
    }

    pub(crate) fn u8(&mut self, v: u8) -> &mut Self {
        self.put(u64::from(v), 8)
    }

    pub(crate) fn u32(&mut self, v: u32) -> &mut Self {
        self.put(u64::from(v), 32)
    }

    pub(crate) fn i32(&mut self, v: i32) -> &mut Self {
        self.u32(v as u32)
    }

    pub(crate) fn u64(&mut self, v: u64) -> &mut Self {
        self.put(v, 64)
    }

    pub(crate) fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        bytes.iter().for_each(|&b| {
            self.u8(b);
        });
        self
    }

    pub(crate) fn finish(&self) -> Vec<u8> {
        self.bytes.clone()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn reads_lsb_first_across_bytes() {
        let mut r = BitReader::new(&[0b1010_1101, 0b0000_0011]);
        assert_eq!(r.read_bits(3, "a").unwrap(), 0b101);
        assert_eq!(r.read_bits(7, "b").unwrap(), 0b111_0101); // bits 3..10
        assert_eq!(r.position(), 10);
        assert_eq!(r.remaining(), 6);
    }

    #[test]
    fn unaligned_words_round_trip() {
        // A 1-bit prefix shifts every later field off the byte boundary.
        let mut bytes = [0u8; 10];
        let value: u64 = 0xDEAD_BEEF_0123_4567;
        let wide = (u128::from(value) << 1) | 1;
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = (wide >> (8 * i)) as u8;
        }
        let mut r = BitReader::new(&bytes);
        assert!(r.read_bit("flag").unwrap());
        assert_eq!(r.read_u64("word").unwrap(), value);
        assert_eq!(r.remaining(), 15);
    }

    #[test]
    fn unaligned_f32_and_signed_reads() {
        let mut w = Vec::new();
        let wide = (u64::from((-5i32) as u32) << 3) | 0b010;
        w.extend_from_slice(&wide.to_le_bytes());
        let mut r = BitReader::new(&w);
        assert_eq!(r.read_bits(3, "p").unwrap(), 0b010);
        assert_eq!(r.read_i32("i").unwrap(), -5);
        let f = 1.5f32.to_bits();
        let shifted = (u64::from(f) << 1).to_le_bytes();
        let mut r = BitReader::new(&shifted);
        r.read_bit("p").unwrap();
        assert_eq!(r.read_f32("f").unwrap(), 1.5);
    }

    #[test]
    fn zero_bits_read_nothing_even_at_the_end() {
        let mut r = BitReader::new(&[]);
        assert_eq!(r.read_bits(0, "z").unwrap(), 0);
        assert!(r.is_empty());
    }

    #[test]
    fn reading_past_the_end_is_a_fault_not_a_panic() {
        let mut r = BitReader::new(&[0xFF]);
        r.read_bits(5, "a").unwrap();
        assert_eq!(r.read_bits(4, "b"), Err(Fault::Truncated { what: "b" }));
        assert_eq!(r.position(), 5, "a failed read consumes nothing");
        assert_eq!(r.read_u64("c"), Err(Fault::Truncated { what: "c" }));
        assert_eq!(r.read_bytes(1, "d"), Err(Fault::Truncated { what: "d" }));
        assert_eq!(
            r.read_bytes(usize::MAX, "e"),
            Err(Fault::Truncated { what: "e" })
        );
    }

    #[test]
    fn max_int_reads_the_top_bit_only_when_it_can_matter() {
        // max 5: 2 low bits; 3 + 4 = 7 >= 5, so a value of 3 has no extra bit,
        // but 0 + 4 = 4 < 5 does.
        let mut r = BitReader::new(&[0b0000_0011]);
        assert_eq!(r.read_max(5, "n").unwrap(), 3);
        assert_eq!(r.position(), 2);
        let mut r = BitReader::new(&[0b0000_0100]);
        assert_eq!(r.read_max(5, "n").unwrap(), 4, "low 0, top bit set");
        assert_eq!(r.position(), 3);
        let mut r = BitReader::new(&[0b0000_0000]);
        assert_eq!(r.read_max(5, "n").unwrap(), 0, "low 0, top bit clear");
    }

    #[test]
    fn max_int_bounds() {
        // Largest value for max 1023 is 1022: 9 low bits (510), top bit set.
        let mut r = BitReader::new(&[0xFE, 0x03]);
        assert_eq!(r.read_max(1023, "n").unwrap(), 1022);
        assert_eq!(r.position(), 10);
        // max 1 and max 0 read no bits at all.
        let mut r = BitReader::new(&[]);
        assert_eq!(r.read_max(1, "n").unwrap(), 0);
        assert_eq!(r.read_max(0, "n").unwrap(), 0);
        // max 2: one low bit; 0 + 2 >= 2, so never a second.
        let mut r = BitReader::new(&[0b01]);
        assert_eq!(r.read_max(2, "n").unwrap(), 1);
        assert_eq!(r.position(), 1);
    }

    #[test]
    fn max_int_truncated_in_the_optional_bit() {
        // max 5: two low bits are present but the optional third is not.
        let mut r = BitReader::new(&[0b00]);
        r.read_bits(6, "skip").unwrap();
        assert!(r.read_max(5, "n").is_err());
    }

    #[test]
    fn optional_reads_the_flag_first() {
        let mut r = BitReader::new(&[0b0000_0011, 0]);
        assert_eq!(r.optional("o", |r| r.read_bits(1, "v")).unwrap(), Some(1));
        let mut r = BitReader::new(&[0b0000_0010]);
        assert_eq!(r.optional("o", |r| r.read_bits(1, "v")).unwrap(), None);
    }
}
