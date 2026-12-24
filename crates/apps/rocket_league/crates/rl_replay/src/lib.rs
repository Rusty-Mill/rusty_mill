//! A first-party Rocket League `.replay` parser, with no external
//! dependencies (ADR-0002 Tier S).
//!
//! Slices P1 and P2 of `rleval/docs/replay-parser-scope.md`. [`parse`] checks
//! the container framing and both CRCs and decodes the header; [`Replay::decode`]
//! then reads the content section's tables and every network frame. `boxcars` is
//! a test oracle only: every committed sample's header, tables and frames must
//! equal what it decodes.
//!
//! The format is described in `rleval/docs/replay-file-format.md`. Errors fail
//! closed and name what was being read and the byte offset.
//!
//! ```no_run
//! let data = std::fs::read("match.replay").unwrap();
//! let replay = rl_replay::parse(&data).unwrap();
//! println!("{:?}", replay.header.get("MapName"));
//! let decoded = replay.decode().unwrap();
//! println!("{} frames", decoded.frames.len());
//! ```

mod attribute;
mod bits;
mod crc;
mod data;
mod error;
mod header;
mod model;
mod network;
mod reader;
mod tables;

pub use attribute::*;
pub use crc::crc;
pub use error::{Error, Fault};
pub use header::{Header, Properties, Property, MAX_PROPERTY_DEPTH, MIN_VERSION};
pub use model::{
    ActorId, Frame, NewActor, ObjectId, Quaternion, Rotation, StreamId, Trajectory,
    UpdatedAttribute, Vector3f, Vector3i,
};
pub use tables::{CacheProp, ClassIndex, ClassNetCache, DebugInfo, KeyFrame, Tables, TickMark};

use reader::Reader;

/// A parsed replay: the decoded header and the still-encoded content section.
#[derive(Debug, Clone, PartialEq)]
pub struct Replay<'a> {
    /// Header section length in bytes, after its CRC word.
    pub header_size: u32,
    /// The header section's stored (and verified) CRC.
    pub header_crc: u32,
    /// The decoded header.
    pub header: Header,
    /// Content section length in bytes, after its CRC word.
    pub content_size: u32,
    /// The content section's stored (and verified) CRC.
    pub content_crc: u32,
    /// The content section's bytes: tables, keyframes and the network stream.
    pub content: &'a [u8],
}

/// A fully decoded replay body: the tables that key the stream, and its frames.
#[derive(Debug, Clone, PartialEq)]
pub struct Decoded {
    /// The object, name and net-cache tables (and the smaller ones).
    pub tables: Tables,
    /// Every network frame, in order.
    pub frames: Vec<Frame>,
}

impl Replay<'_> {
    /// Decode the content section: its tables and the whole network stream.
    ///
    /// Fails closed: an unknown class, an unrecognised property or a stream
    /// that ends early is an [`Error`] naming the frame and bit offset, never
    /// a guess or a panic.
    pub fn decode(&self) -> Result<Decoded, Error> {
        // The content bytes start after both section headers and the header data.
        let base = 16 + self.header_size as usize;
        let (tables, network) = tables::parse(self.content, base)?;
        let frames = network::decode(&self.header, &tables, network)?;
        Ok(Decoded { tables, frames })
    }
}

/// Parse a replay file's container and header.
///
/// Bytes after the content section are an error ([`Error::TrailingContentData`]),
/// as are bytes after the header's property map.
///
/// Both CRCs are always checked, so a corrupt file is reported as such rather
/// than as a confusing decode error further in. Array and struct nesting share
/// a limit of [`MAX_PROPERTY_DEPTH`] levels; deeper headers return
/// [`Error::NestingLimit`].
pub fn parse(data: &[u8]) -> Result<Replay<'_>, Error> {
    let mut r = Reader::new(data, 0);
    let (header_size, header_crc, header_offset, header_data) = section(&mut r, "header")?;
    let header = header::parse(&mut Reader::new(header_data, header_offset))?;
    let (content_size, content_crc, _, content) = section(&mut r, "content")?;
    if r.remaining() > 0 {
        return Err(Error::TrailingContentData {
            offset: r.offset(),
            bytes: r.remaining(),
        });
    }
    Ok(Replay {
        header_size,
        header_crc,
        header,
        content_size,
        content_crc,
        content,
    })
}

/// One `size, crc, data` section, with its CRC verified. Returns the size, the
/// CRC, the data's absolute offset and the data.
fn section<'a>(
    r: &mut Reader<'a>,
    name: &'static str,
) -> Result<(u32, u32, usize, &'a [u8]), Error> {
    let size = r.u32("section size")?;
    let stored = r.u32("section crc")?;
    let offset = r.offset();
    let data = r.take(size as usize, name)?;
    let actual = crc(data);
    if actual != stored {
        return Err(Error::Crc {
            section: name,
            stored,
            actual,
            offset,
        });
    }
    Ok((size, stored, offset, data))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    fn minimal_header() -> Vec<u8> {
        let mut h = Vec::new();
        for v in [868i32, 27, 10] {
            h.extend_from_slice(&v.to_le_bytes());
        }
        for s in ["TAGame.Replay_Soccar_TA", "None"] {
            h.extend_from_slice(&(s.len() as i32 + 1).to_le_bytes());
            h.extend_from_slice(s.as_bytes());
            h.push(0);
        }
        h
    }

    fn file(header: &[u8], content: &[u8]) -> Vec<u8> {
        let mut f = Vec::new();
        for section in [header, content] {
            f.extend_from_slice(&(section.len() as u32).to_le_bytes());
            f.extend_from_slice(&crc(section).to_le_bytes());
            f.extend_from_slice(section);
        }
        f
    }

    #[test]
    fn parses_a_minimal_file() {
        let data = file(&minimal_header(), b"body");
        let replay = parse(&data).unwrap();
        assert_eq!(replay.header.engine_version, 868);
        assert!(replay.header.properties.is_empty());
        assert_eq!(replay.content, b"body");
    }

    #[test]
    fn bytes_after_the_content_section_are_refused() {
        let valid = file(&minimal_header(), b"body");
        assert!(parse(&valid).is_ok());
        let mut data = valid.clone();
        data.extend_from_slice(b"garbage");
        assert_eq!(
            parse(&data).unwrap_err(),
            Error::TrailingContentData {
                offset: valid.len(),
                bytes: 7
            }
        );
    }

    #[test]
    fn a_flipped_content_byte_is_a_crc_error() {
        let mut data = file(&minimal_header(), b"body");
        let last = data.len() - 1;
        data[last] ^= 1;
        assert!(matches!(
            parse(&data),
            Err(Error::Crc {
                section: "content",
                offset,
                ..
            }) if offset == 8 + minimal_header().len() + 8
        ));
    }

    #[test]
    fn version_and_trailing_header_errors_carry_absolute_offsets() {
        let mut old = minimal_header();
        old[4..8].copy_from_slice(&17i32.to_le_bytes()); // licensee 17: no net version
        assert!(matches!(
            parse(&file(&old, b"")),
            Err(Error::UnsupportedVersion { offset: 8, .. })
        ));
        let mut trailing = minimal_header();
        trailing.push(0);
        assert_eq!(
            parse(&file(&trailing, b"")).unwrap_err(),
            Error::TrailingHeaderData {
                offset: 8 + trailing.len() - 1,
                bytes: 1
            }
        );
        let mut data = file(&minimal_header(), b"body");
        data[8] ^= 1; // first header byte
        assert!(matches!(
            parse(&data),
            Err(Error::Crc {
                section: "header",
                offset: 8,
                ..
            })
        ));
    }

    #[test]
    fn a_short_file_is_truncated_not_a_panic() {
        let data = file(&minimal_header(), b"body");
        for cut in [0, 3, 8, 20, data.len() - 1] {
            assert!(
                matches!(parse(&data[..cut]), Err(Error::Truncated { .. })),
                "cut at {cut}"
            );
        }
    }

    #[test]
    fn header_errors_carry_absolute_offsets() {
        let mut header = minimal_header();
        header.truncate(header.len() - 9); // drop the "None" key
        let err = parse(&file(&header, b"")).unwrap_err();
        let Error::Truncated { offset, .. } = err else {
            panic!("{err}");
        };
        assert_eq!(offset, 8 + header.len());
    }
}
