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
}
