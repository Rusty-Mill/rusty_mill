//! File bytes as a pure function of [`Content`]: `fill` writes any byte range
//! at memory speed, so the writer streams and never holds a file in memory.

use crate::plan::{BLOCK, Content};
use crate::rng::Rng;

const STREAM_BYTES: u64 = 2;
const BLOCK_USIZE: usize = 64 << 10;

/// The pseudo-random block `k` of content id `id`.
fn opaque_block(id: u64, k: u64, out: &mut [u8; BLOCK_USIZE]) {
    let mut rng = Rng::keyed(id, STREAM_BYTES, k);
    for chunk in out.as_chunks_mut::<8>().0 {
        chunk.copy_from_slice(&rng.next_u64().to_le_bytes());
    }
}

/// Fills `buf` with the bytes of content id `id` starting at `offset`.
pub fn opaque_fill(id: u64, offset: u64, buf: &mut [u8]) {
    let mut block = [0u8; BLOCK_USIZE];
    let mut done = 0usize;
    while done < buf.len() {
        let pos = offset + done as u64;
        let k = pos / BLOCK;
        // `pos % BLOCK` is below 64 KiB.
        #[allow(clippy::cast_possible_truncation)]
        let start = (pos % BLOCK) as usize;
        opaque_block(id, k, &mut block);
        let n = (BLOCK_USIZE - start).min(buf.len() - done);
        buf[done..done + n].copy_from_slice(&block[start..start + n]);
        done += n;
    }
}

/// Fills `buf` with the bytes of a non-image `content` starting at `offset`.
/// Images are encoded whole by [`crate::image::encode`]; asking for one here
/// leaves `buf` untouched and returns `false`.
#[must_use]
pub fn fill(content: &Content, offset: u64, buf: &mut [u8]) -> bool {
    match content {
        Content::Empty => {}
        Content::Opaque { id } => opaque_fill(*id, offset, buf),
        Content::Variant { id, flips } => {
            opaque_fill(*id, offset, buf);
            let end = offset + buf.len() as u64;
            for &f in flips.iter().filter(|&&f| (offset..end).contains(&f)) {
                // `f - offset` is below `buf.len()`.
                #[allow(clippy::cast_possible_truncation)]
                let i = (f - offset) as usize;
                buf[i] = !buf[i];
            }
        }
        Content::Prefix {
            prefix,
            tail,
            prefix_len,
        } => {
            let split = prefix_len.saturating_sub(offset).min(buf.len() as u64);
            // `split` is at most `buf.len()`.
            #[allow(clippy::cast_possible_truncation)]
            let (head, rest) = buf.split_at_mut(split as usize);
            opaque_fill(*prefix, offset, head);
            opaque_fill(*tail, offset + split, rest);
        }
        Content::Image(_) => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(content: &Content, offset: u64, len: usize) -> Vec<u8> {
        let mut v = vec![0u8; len];
        assert!(fill(content, offset, &mut v));
        v
    }

    #[test]
    fn any_range_matches_the_whole() {
        let c = Content::Opaque { id: 5 };
        let whole = bytes(&c, 0, 200_000);
        assert_eq!(bytes(&c, 65_530, 20), whole[65_530..65_550]);
        assert_eq!(bytes(&c, 131_071, 1), whole[131_071..131_072]);
        assert_ne!(bytes(&Content::Opaque { id: 6 }, 0, 64), whole[..64]);
    }

    #[test]
    fn variant_differs_only_at_the_flips() {
        let a = bytes(&Content::Opaque { id: 9 }, 0, 300_000);
        let v = bytes(
            &Content::Variant {
                id: 9,
                flips: [150_000, 299_999],
            },
            0,
            300_000,
        );
        let diff: Vec<usize> = (0..a.len()).filter(|&i| a[i] != v[i]).collect();
        assert_eq!(diff, [150_000, 299_999]);
        let part = bytes(
            &Content::Variant {
                id: 9,
                flips: [150_000, 299_999],
            },
            149_999,
            2,
        );
        assert_eq!(part, [a[149_999], !a[150_000]]);
    }

    #[test]
    fn prefix_pairs_share_exactly_the_prefix() {
        let x = Content::Prefix {
            prefix: 1,
            tail: 2,
            prefix_len: BLOCK,
        };
        let y = Content::Prefix {
            prefix: 1,
            tail: 3,
            prefix_len: BLOCK,
        };
        let (a, b) = (bytes(&x, 0, 140_000), bytes(&y, 0, 140_000));
        assert_eq!(a[..65_536], b[..65_536]);
        assert_ne!(a[65_536..65_600], b[65_536..65_600]);
        assert_eq!(
            bytes(&x, 65_000, 1_000),
            a[65_000..66_000],
            "a range across the split"
        );
    }
}
