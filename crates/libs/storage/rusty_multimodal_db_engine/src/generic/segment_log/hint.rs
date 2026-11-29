//! Hint files: one segment's row list, so open can build the key
//! directory without reading every payload (paged-records design §7.4).
//!
//! A hint is only an accelerator. A scan of the segment is always correct,
//! so any doubt about a hint means ignoring it.
//!
//! Layout: the tagged header (magic `MMDBHNT\0`, version 1, fingerprint
//! slot 0, tag hash), then `store_uuid` (16), `segment` (u32), `first_seq`
//! (u64), `segment_len` (u64), `entries` (u64), then one row per entry
//! (`kind` u8, `id` W bytes, `seq` u64, `offset` u32, `len` u32), then a
//! CRC-32 of every byte before it, header included.

use super::error::SegmentError;
use super::format::{frame_len, EntryKind, Row, SEGMENT_HEADER_LEN, UUID_LEN};
use crate::durability::crc::crc32;
use crate::durability::sync_parent_dir;
use crate::generic::record_blob::{encode_tagged_image, parse_tagged_header, TAGGED_HEADER_LEN};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

const HINT_MAGIC: [u8; 8] = *b"MMDBHNT\0";
const HINT_VERSION: u32 = 1;
/// `store_uuid`, `segment`, `first_seq`, `segment_len`, `entries`.
const FIXED_BODY_LEN: usize = UUID_LEN + 4 + 8 + 8 + 8;
const CRC_LEN: usize = 4;

const fn row_len(id_width: usize) -> usize {
    1 + id_width + 8 + 4 + 4
}

/// What a hint must say to be trusted: the store, the segment it claims
/// to describe, and that segment's header and length as found on disk.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Expect<'a> {
    pub(crate) tag: &'a str,
    pub(crate) store_uuid: &'a [u8; UUID_LEN],
    pub(crate) segment: u32,
    pub(crate) first_seq: u64,
    pub(crate) segment_len: u64,
    pub(crate) id_width: usize,
}

/// The bytes of a hint describing `rows`.
pub(crate) fn encode(expect: &Expect<'_>, rows: &[Row]) -> Vec<u8> {
    let mut body = Vec::with_capacity(FIXED_BODY_LEN + rows.len() * row_len(expect.id_width));
    body.extend_from_slice(expect.store_uuid);
    body.extend_from_slice(&expect.segment.to_le_bytes());
    body.extend_from_slice(&expect.first_seq.to_le_bytes());
    body.extend_from_slice(&expect.segment_len.to_le_bytes());
    body.extend_from_slice(&(rows.len() as u64).to_le_bytes());
    for row in rows {
        body.push(row.kind.to_byte());
        body.extend_from_slice(&row.id);
        body.extend_from_slice(&row.seq.to_le_bytes());
        body.extend_from_slice(&row.offset.to_le_bytes());
        body.extend_from_slice(&row.len.to_le_bytes());
    }
    let mut image = encode_tagged_image(&HINT_MAGIC, HINT_VERSION, 0, expect.tag, &body);
    let crc = crc32(&image);
    image.extend_from_slice(&crc.to_le_bytes());
    image
}

/// The rows of `bytes` if every check in §7.4 holds, or why not.
///
/// Beyond the design's list (CRC; store, segment, `first_seq` and length
/// match; rows in increasing offset order, known kinds, inside the
/// segment, no overlap), the rows must also tile the segment exactly:
/// the first starts right after the header, each starts where the last
/// ended, and the last ends at `segment_len`. Every hint this log writes
/// does, and a hint that skipped an entry would otherwise lose a record
/// without a word.
pub(crate) fn decode(bytes: &[u8], expect: &Expect<'_>) -> Result<Vec<Row>, String> {
    parse_tagged_header(bytes, &HINT_MAGIC, HINT_VERSION, expect.tag)?;
    let Some((covered, crc)) = bytes.split_last_chunk::<CRC_LEN>() else {
        return Err("too short for a CRC".to_owned());
    };
    if covered.len() < TAGGED_HEADER_LEN + FIXED_BODY_LEN {
        return Err("too short for the hint body".to_owned());
    }
    if crc32(covered) != u32::from_le_bytes(*crc) {
        return Err("CRC mismatch".to_owned());
    }
    let mut cursor = Cursor(&covered[TAGGED_HEADER_LEN..]);
    let uuid = cursor.take(UUID_LEN)?;
    if uuid != expect.store_uuid {
        return Err("store UUID mismatch".to_owned());
    }
    let segment = cursor.u32()?;
    let first_seq = cursor.u64()?;
    let segment_len = cursor.u64()?;
    let entries = cursor.u64()?;
    if segment != expect.segment {
        return Err(format!(
            "describes segment {segment}, not {}",
            expect.segment
        ));
    }
    if first_seq != expect.first_seq {
        return Err("first seq differs from the segment header's".to_owned());
    }
    if segment_len != expect.segment_len {
        return Err("segment length differs from the file's".to_owned());
    }
    let width = row_len(expect.id_width);
    // Bound the allocation by the bytes actually present before trusting
    // the count.
    let fits = (cursor.0.len() / width) as u64;
    if entries != fits || cursor.0.len() % width != 0 {
        return Err("row count does not match the hint's length".to_owned());
    }
    let mut rows = Vec::with_capacity(cursor.0.len() / width);
    let mut next = SEGMENT_HEADER_LEN as u64;
    for _ in 0..entries {
        let kind = EntryKind::from_byte(cursor.take(1)?[0]).ok_or("row with an unknown kind")?;
        let id = cursor.take(expect.id_width)?.to_vec();
        let seq = cursor.u64()?;
        let offset = cursor.u32()?;
        let len = cursor.u32()?;
        if kind == EntryKind::Tombstone && len != 0 {
            return Err("tombstone row with a payload".to_owned());
        }
        if u64::from(offset) != next {
            return Err(format!(
                "row at offset {offset} does not start where the previous entry ends ({next})"
            ));
        }
        next = u64::from(offset) + frame_len(expect.id_width, len);
        if next > segment_len {
            return Err(format!(
                "row at offset {offset} runs past the segment's end"
            ));
        }
        rows.push(Row {
            kind,
            id,
            seq,
            offset,
            len,
        });
    }
    if next != segment_len {
        return Err("rows stop short of the segment's end".to_owned());
    }
    Ok(rows)
}

/// Install `image` at `path`: temp file, `sync_data`, rename, directory
/// sync, the way a record blob is installed. A crash leaves the old hint,
/// the new one, or a temp file that the next open deletes.
pub(crate) fn install(path: &Path, image: &[u8]) -> Result<(), SegmentError> {
    let io = |op: &'static str| {
        move |source: std::io::Error| SegmentError::Io {
            path: path.to_path_buf(),
            op,
            source,
        }
    };
    let tmp = temp_path(path);
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&tmp)
        .map_err(io("create hint temp file"))?;
    file.write_all(image).map_err(io("write hint"))?;
    file.sync_data().map_err(io("sync hint"))?;
    drop(file);
    #[cfg(feature = "test-support")]
    if crate::test_support::take_fault(|fault| fault == crate::test_support::Fault::HintInstall)
        .is_some()
    {
        return Err(io("rename hint")(std::io::Error::other(
            "injected hint install failure",
        )));
    }
    std::fs::rename(&tmp, path).map_err(io("rename hint"))?;
    sync_parent_dir(path).map_err(io("sync directory after hint install"))
}

/// The temp name a hint is written under before its rename.
pub(crate) fn temp_path(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    PathBuf::from(tmp)
}

/// A bounds-checked reader over the hint body.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (head, rest) = self.0.split_at_checked(n).ok_or("hint ends mid-field")?;
        self.0 = rest;
        Ok(head)
    }

    fn u32(&mut self) -> Result<u32, String> {
        let bytes = self.take(4)?;
        let mut buf = [0u8; 4];
        buf.copy_from_slice(bytes);
        Ok(u32::from_le_bytes(buf))
    }

    fn u64(&mut self) -> Result<u64, String> {
        let bytes = self.take(8)?;
        let mut buf = [0u8; 8];
        buf.copy_from_slice(bytes);
        Ok(u64::from_le_bytes(buf))
    }
}
