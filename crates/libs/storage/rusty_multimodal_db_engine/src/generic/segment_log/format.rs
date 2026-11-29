//! The segment file's bytes: its header, the entry frame, and the scan
//! that walks entries and stops at the first bad one (paged-records
//! design §7.4).
//!
//! All integers are little-endian. `W` is the id width the log was opened
//! with (`<R::Id as MmapFieldValue>::BYTE_WIDTH` once a store uses it).

use super::error::SegmentError;
use crate::durability::crc::Crc32;
use crate::generic::record_blob::{encode_tagged_image, parse_tagged_header, TAGGED_HEADER_LEN};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

/// The segment magic.
pub(crate) const SEGMENT_MAGIC: [u8; 8] = *b"MMDBSEG\0";
/// The segment format version.
pub(crate) const SEGMENT_VERSION: u32 = 1;
/// Bytes of the store UUID that follows the tagged header.
pub(crate) const UUID_LEN: usize = 16;
/// The tagged header (magic, version, first `seq` in the fingerprint
/// slot, tag hash) and the store UUID: 44 bytes. Where the first entry
/// starts.
pub(crate) const SEGMENT_HEADER_LEN: usize = TAGGED_HEADER_LEN + UUID_LEN;

/// Where the tagged header keeps its `u64` fingerprint, which a segment
/// uses for its first `seq`: after the 8-byte magic and `u32` version.
const FIRST_SEQ_OFFSET: usize = 12;
/// Where the tagged header keeps its `u64` tag hash.
const TAG_HASH_OFFSET: usize = FIRST_SEQ_OFFSET + 8;

/// What an entry records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryKind {
    /// A record body.
    Put,
    /// The record is gone; carries no payload.
    Tombstone,
}

impl EntryKind {
    pub(crate) const fn to_byte(self) -> u8 {
        match self {
            EntryKind::Put => 0,
            EntryKind::Tombstone => 1,
        }
    }

    pub(crate) const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(EntryKind::Put),
            1 => Some(EntryKind::Tombstone),
            _ => None,
        }
    }
}

/// One entry as the log knows it without its payload: what a scan or a
/// hint yields, and what a store's key directory is built from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) kind: EntryKind,
    pub(crate) id: Vec<u8>,
    pub(crate) seq: u64,
    /// Byte offset of the entry's first byte (its `kind`) in the segment.
    pub(crate) offset: u32,
    /// Payload length; 0 for a tombstone.
    pub(crate) len: u32,
}

/// The fixed part of an entry: `kind`, `id`, `seq`, `len`, `crc`.
pub(crate) const fn frame_header_len(id_width: usize) -> usize {
    1 + id_width + 8 + 4 + 4
}

/// The whole entry: fixed part plus payload.
pub(crate) const fn frame_len(id_width: usize, payload_len: u32) -> u64 {
    frame_header_len(id_width) as u64 + payload_len as u64
}

/// The 44 header bytes of a segment.
pub(crate) fn encode_header(tag: &str, store_uuid: &[u8; UUID_LEN], first_seq: u64) -> Vec<u8> {
    encode_tagged_image(&SEGMENT_MAGIC, SEGMENT_VERSION, first_seq, tag, store_uuid)
}

/// Check a segment's header against this log's tag and UUID and return
/// its first `seq`. A short file is the caller's case (§8.3), not this
/// function's: it is reported as foreign here.
pub(crate) fn parse_header(
    path: &Path,
    bytes: &[u8],
    tag: &str,
    store_uuid: &[u8; UUID_LEN],
) -> Result<u64, SegmentError> {
    let foreign = |cause: String| SegmentError::Foreign {
        path: path.to_path_buf(),
        cause,
    };
    let first_seq =
        parse_tagged_header(bytes, &SEGMENT_MAGIC, SEGMENT_VERSION, tag).map_err(foreign)?;
    let uuid = bytes
        .get(TAGGED_HEADER_LEN..SEGMENT_HEADER_LEN)
        .ok_or_else(|| foreign("file too short for the store UUID".to_owned()))?;
    if uuid != store_uuid {
        return Err(foreign(
            "store UUID mismatch: the segment belongs to another store".to_owned(),
        ));
    }
    Ok(first_seq)
}

/// Whether `bytes`, shorter than a header, could be the start of a header
/// this log would write: every byte matches except the first `seq`, whose
/// value is not known in advance. A crash while creating a segment leaves
/// such a file (§8.3), and it is safe to delete.
pub(crate) fn is_header_prefix(bytes: &[u8], tag: &str, store_uuid: &[u8; UUID_LEN]) -> bool {
    if bytes.len() >= SEGMENT_HEADER_LEN {
        return false;
    }
    let template = encode_header(tag, store_uuid, 0);
    bytes.iter().enumerate().all(|(i, b)| {
        (FIRST_SEQ_OFFSET..TAG_HASH_OFFSET).contains(&i) || template.get(i) == Some(b)
    })
}

/// The bytes of one entry.
pub(crate) fn encode_entry(
    kind: EntryKind,
    id: &[u8],
    seq: u64,
    payload: &[u8],
    len: u32,
) -> Vec<u8> {
    let mut frame = Vec::with_capacity(frame_header_len(id.len()) + payload.len());
    frame.push(kind.to_byte());
    frame.extend_from_slice(id);
    frame.extend_from_slice(&seq.to_le_bytes());
    frame.extend_from_slice(&len.to_le_bytes());
    let crc = Crc32::new().update(&frame).update(payload).finish();
    frame.extend_from_slice(&crc.to_le_bytes());
    frame.extend_from_slice(payload);
    frame
}

/// A frame's fixed fields, decoded but not yet checked against its CRC.
pub(crate) struct FrameHeader<'a> {
    pub(crate) kind: u8,
    pub(crate) id: &'a [u8],
    pub(crate) seq: u64,
    pub(crate) len: u32,
    pub(crate) crc: u32,
}

/// Split the fixed part of a frame. `head` must be exactly
/// [`frame_header_len`] bytes.
pub(crate) fn split_frame_header(head: &[u8], id_width: usize) -> Option<FrameHeader<'_>> {
    if head.len() != frame_header_len(id_width) {
        return None;
    }
    let (kind, rest) = head.split_first()?;
    let (id, rest) = rest.split_at_checked(id_width)?;
    let (seq, rest) = rest.split_first_chunk::<8>()?;
    let (len, rest) = rest.split_first_chunk::<4>()?;
    let crc = rest.first_chunk::<4>()?;
    Some(FrameHeader {
        kind: *kind,
        id,
        seq: u64::from_le_bytes(*seq),
        len: u32::from_le_bytes(*len),
        crc: u32::from_le_bytes(*crc),
    })
}

/// The CRC an intact frame with this fixed part and payload carries.
pub(crate) fn frame_crc(head: &[u8], payload: &[u8]) -> u32 {
    // The CRC covers every fixed field before the CRC itself.
    let covered = head.len().saturating_sub(4);
    Crc32::new()
        .update(&head[..covered])
        .update(payload)
        .finish()
}

/// Where a scan stopped.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ScanEnd {
    /// End of the last good entry: the length the segment keeps.
    pub(crate) valid_end: u64,
    /// The first bad entry's offset and why it is bad, when the scan did
    /// not reach the end of the file.
    pub(crate) bad: Option<(u64, &'static str)>,
}

/// Walk every entry of the segment at `path`, `len` bytes long, from just
/// after its header, calling `visit` for each good one in file order. The
/// scan stops at the first bad entry (a short frame, a `len` past the end,
/// an unknown kind, a tombstone with a payload, `seq` 0, which is what a
/// zeroed tail reads as, or a CRC mismatch) and reports it; whether that
/// is a torn tail or corruption is the caller's call (§8.3).
pub(crate) fn scan(
    path: &Path,
    len: u64,
    id_width: usize,
    visit: &mut dyn FnMut(Row),
) -> Result<ScanEnd, SegmentError> {
    let io = |op: &'static str| {
        move |source: std::io::Error| SegmentError::Io {
            path: path.to_path_buf(),
            op,
            source,
        }
    };
    let file = File::open(path).map_err(io("open for scan"))?;
    let mut reader = BufReader::with_capacity(1 << 16, file);
    let mut skip = [0u8; SEGMENT_HEADER_LEN];
    reader.read_exact(&mut skip).map_err(io("read header"))?;
    let head_len = frame_header_len(id_width);
    let mut head = vec![0u8; head_len];
    let mut payload = Vec::new();
    let mut at = SEGMENT_HEADER_LEN as u64;
    let bad = |at: u64, why: &'static str| {
        Ok(ScanEnd {
            valid_end: at,
            bad: Some((at, why)),
        })
    };
    while at < len {
        if len - at < head_len as u64 {
            return bad(at, "short frame");
        }
        reader.read_exact(&mut head).map_err(io("read entry"))?;
        let Some(frame) = split_frame_header(&head, id_width) else {
            return bad(at, "short frame");
        };
        let Some(kind) = EntryKind::from_byte(frame.kind) else {
            return bad(at, "unknown entry kind");
        };
        if frame.seq == 0 {
            return bad(at, "zeroed frame");
        }
        if kind == EntryKind::Tombstone && frame.len != 0 {
            return bad(at, "tombstone with a payload");
        }
        let end = at + frame_len(id_width, frame.len);
        if end > len {
            return bad(at, "length past the end of the segment");
        }
        let Ok(offset) = u32::try_from(at) else {
            return bad(at, "entry offset past the u32 range");
        };
        payload.resize(frame.len as usize, 0);
        reader
            .read_exact(&mut payload)
            .map_err(io("read payload"))?;
        if frame_crc(&head, &payload) != frame.crc {
            return bad(at, "CRC mismatch");
        }
        visit(Row {
            kind,
            id: frame.id.to_vec(),
            seq: frame.seq,
            offset,
            len: frame.len,
        });
        at = end;
    }
    Ok(ScanEnd {
        valid_end: at,
        bad: None,
    })
}
