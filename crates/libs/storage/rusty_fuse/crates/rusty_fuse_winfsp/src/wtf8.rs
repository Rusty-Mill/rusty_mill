//! UTF-16 to and from WTF-8, the byte form of a port `Name` on Windows (DECISIONS D8).
//! WTF-8 is UTF-8 that may also carry unpaired surrogates, which NTFS-style names can hold.

/// Encodes UTF-16 units as WTF-8. Never fails.
pub(crate) fn encode(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len());
    for unit in char::decode_utf16(units.iter().copied()) {
        match unit {
            Ok(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            Err(lone) => {
                let s = lone.unpaired_surrogate();
                // Three-byte form; a surrogate is always 0xD800..=0xDFFF.
                out.extend_from_slice(&[
                    0xE0 | (s >> 12) as u8,
                    0x80 | ((s >> 6) & 0x3F) as u8,
                    0x80 | (s & 0x3F) as u8,
                ]);
            }
        }
    }
    out
}

/// Decodes WTF-8 to UTF-16; `None` when the bytes are not WTF-8.
pub(crate) fn decode(bytes: &[u8]) -> Option<Vec<u16>> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                out.extend(text.encode_utf16());
                return Some(out);
            }
            Err(e) => {
                let (good, bad) = rest.split_at(e.valid_up_to());
                out.extend(std::str::from_utf8(good).ok()?.encode_utf16());
                // Only an encoded surrogate, ED A0..BF 80..BF, is allowed beyond UTF-8.
                let [0xED, b @ 0xA0..=0xBF, c @ 0x80..=0xBF, tail @ ..] = bad else {
                    return None;
                };
                out.push(0xD000 | (u16::from(b & 0x3F) << 6) | u16::from(c & 0x3F));
                rest = tail;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_text_pairs_and_lone_surrogates() {
        let pair: Vec<u16> = "a\u{e9}\u{1F600}".encode_utf16().collect();
        for units in [
            pair,
            vec![],
            vec![0xD800],
            vec![0xDFFF, u16::from(b'x')],
            vec![0xDC00, 0xD800],
        ] {
            assert_eq!(decode(&encode(&units)), Some(units.clone()), "{units:x?}");
        }
    }

    #[test]
    fn refuses_bytes_that_are_not_wtf8() {
        for bad in [&[0xFF][..], &[0xC0, 0x80], &[0xED, 0xA0], b"ok\x80"] {
            assert_eq!(decode(bad), None, "{bad:x?}");
        }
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
    }

    const CASES: usize = 20_000;

    /// Units drawn so that surrogates, lone and paired, are common.
    fn units(rng: &mut Rng) -> Vec<u16> {
        (0..rng.next() % 12)
            .map(|_| match rng.next() % 3 {
                0 => 0xD800 + (rng.next() % 0x800) as u16,
                1 => rng.next() as u16,
                _ => 0x20 + (rng.next() % 0x5F) as u16,
            })
            .collect()
    }

    #[test]
    fn fuzz_every_unit_sequence_round_trips() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        for _ in 0..CASES {
            let u = units(&mut rng);
            assert_eq!(decode(&encode(&u)), Some(u.clone()), "{u:x?}");
        }
    }

    #[test]
    fn fuzz_text_encodes_as_plain_utf8() {
        let mut rng = Rng(3);
        for _ in 0..CASES {
            let u = units(&mut rng);
            if let Ok(text) = String::from_utf16(&u) {
                assert_eq!(encode(&u), text.as_bytes(), "{u:x?}");
            }
        }
    }

    #[test]
    fn fuzz_arbitrary_bytes_never_panic_and_accepted_ones_re_encode_exactly() {
        let mut rng = Rng(5);
        for _ in 0..CASES {
            let bytes: Vec<u8> = (0..rng.next() % 10)
                .map(|_| match rng.next() % 4 {
                    0 => 0xED,
                    1 => 0xA0 + (rng.next() % 0x20) as u8,
                    _ => rng.next() as u8,
                })
                .collect();
            if let Some(u) = decode(&bytes) {
                // WTF-8 is canonical: what decodes comes back byte for byte, except
                // for the known gap below (a high then a low surrogate, each encoded alone).
                if u.windows(2)
                    .any(|w| (0xD800..0xDC00).contains(&w[0]) && (0xDC00..0xE000).contains(&w[1]))
                {
                    continue;
                }
                assert_eq!(encode(&u), bytes, "{bytes:x?}");
            }
        }
    }

    /// Finding of card #1942: `decode` takes a surrogate pair written as two 3-byte
    /// sequences (CESU-8 style), which `encode` never emits, so two byte names reach one
    /// UTF-16 name. Un-ignore when `decode` refuses it (a runtime change, not made here).
    #[test]
    #[ignore = "known gap: decode accepts a split surrogate pair; see doc comment"]
    fn a_split_surrogate_pair_is_not_wtf8() {
        assert_eq!(decode(&[0xED, 0xA0, 0x80, 0xED, 0xB0, 0x80]), None);
    }
}
